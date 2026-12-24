// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the records a sealed backup holds.

use std::collections::BTreeMap;

use super::{
    BLOCK_MAX, Broken, DROPPED, FILE, MANIFEST, Read, ReadError, RecordIn, RecordOut, Sha384, Sink,
    Totals, Write, WriteError, Writer, io, read,
};

/// Takes records in memory; the marks are the stream's to test.
impl RecordOut for Vec<u8> {
    fn record_begins(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RecordIn for &[u8] {
    fn record_begins(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Keeps the files in memory. A file is `whole` once `end` was called.
#[derive(Default, Debug)]
struct Kept {
    files: BTreeMap<String, Vec<u8>>,
    whole: Vec<String>,
    open: String,
}

impl Sink for Kept {
    fn begin(&mut self, path: &str) -> io::Result<()> {
        self.open = path.to_owned();
        self.files.insert(path.to_owned(), Vec::new());
        Ok(())
    }
    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        let file = self.files.get_mut(&self.open).expect("a file is open");
        file.extend_from_slice(bytes);
        Ok(())
    }
    fn end(&mut self) -> io::Result<()> {
        self.whole.push(self.open.clone());
        Ok(())
    }
    fn dropped_tenant(&mut self, path: &str) -> io::Result<()> {
        let under = format!("{path}/");
        self.files.retain(|name, _| !name.starts_with(&under));
        Ok(())
    }
    fn dropped_file(&mut self, path: &str) -> io::Result<()> {
        self.files
            .remove(path)
            .map(drop)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

/// Two files kept, one dropped, one of a dropped tenant, and the totals the manifest got.
fn sample() -> (Vec<u8>, Totals) {
    let mut to = Writer::new(Vec::new());
    to.file("tenants/a1/objects/00", &mut &b"gone"[..])
        .expect("written");
    to.file("tenants/a1/catalog.sqlite", &mut &b""[..])
        .expect("written");
    to.dropped_file("tenants/a1/objects/00").expect("written");
    to.file("tenants/b2/catalog.sqlite", &mut &b"removed"[..])
        .expect("written");
    to.dropped_tenant("tenants/b2").expect("written");
    to.file("server.sqlite", &mut &b"registry"[..])
        .expect("written");
    let mut stated = None;
    let bytes = to
        .finish(|totals| {
            stated = Some(totals);
            b"{}".to_vec()
        })
        .expect("finished");
    (bytes, stated.expect("the manifest was asked for"))
}

fn read_all(bytes: &[u8]) -> Result<(Kept, Vec<u8>, Totals), ReadError> {
    let mut kept = Kept::default();
    let read = read(&mut &bytes[..], &mut kept)?;
    Ok((kept, read.manifest, read.totals))
}

#[test]
fn what_is_written_is_read_back_with_the_same_totals() {
    let (bytes, stated) = sample();
    let (kept, manifest, totals) = read_all(&bytes).expect("reads");
    assert_eq!(
        kept.files,
        BTreeMap::from([
            ("server.sqlite".to_owned(), b"registry".to_vec()),
            ("tenants/a1/catalog.sqlite".to_owned(), Vec::new()),
        ]),
        "the kept files, the dropped one gone"
    );
    assert_eq!(manifest, b"{}", "the manifest's bytes");
    assert_eq!(totals, stated, "both sides count the same list");
    assert_eq!(
        (totals.files, totals.dropped, totals.bytes),
        (4, 2, 19),
        "four files sent, one and a tenant dropped, 19 bytes"
    );
}

/// The layout, byte for byte, as the format page states it.
#[test]
fn the_layout_is_the_documented_one() {
    let mut to = Writer::new(Vec::new());
    to.file("a", &mut &b"abc"[..]).expect("written");
    let bytes = to.finish(|_| b"{}".to_vec()).expect("finished");
    let mut want = b"\x01\x00\x01a\x00\x00\x00\x03abc\x00\x00\x00\x00".to_vec();
    want.extend_from_slice(&3u64.to_be_bytes());
    want.extend_from_slice(&Sha384::of(b"abc").0);
    want.extend_from_slice(b"\x03\x00\x00\x00\x02{}");
    assert_eq!(bytes, want, "one file and the manifest");
}

#[test]
fn a_file_longer_than_a_block_is_read_back_whole() {
    for size in [BLOCK_MAX - 1, BLOCK_MAX, BLOCK_MAX + 1, 2 * BLOCK_MAX] {
        let content: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
        let mut to = Writer::new(Vec::new());
        let written = to.file("big", &mut &content[..]).expect("written");
        assert_eq!(written, size as u64, "its size");
        let bytes = to.finish(|_| Vec::new()).expect("finished");
        let (kept, _, _) = read_all(&bytes).expect("reads");
        assert!(kept.files["big"] == content, "{size} bytes read back");
    }
}

/// T4: nothing short of the whole stream reads as a backup.
#[test]
fn records_cut_at_any_byte_are_refused() {
    let (bytes, _) = sample();
    for cut in 0..bytes.len() {
        assert!(
            matches!(read_all(&bytes[..cut]), Err(ReadError::Stream(_))),
            "cut after {cut} of {} bytes",
            bytes.len()
        );
    }
}

#[test]
fn a_changed_file_is_named_and_never_called_whole() {
    let (mut bytes, _) = sample();
    let at = bytes
        .windows(8)
        .position(|w| w == b"registry")
        .expect("the content");
    bytes[at] ^= 1;
    let mut kept = Kept::default();
    let error = read(&mut &bytes[..], &mut kept).expect_err("refused");
    assert!(
        matches!(&error, ReadError::Changed(path) if path == "server.sqlite"),
        "{error}"
    );
    assert!(
        !kept.whole.contains(&"server.sqlite".to_owned()),
        "the sink is not told it is whole"
    );
}

#[test]
fn a_wrong_stated_size_is_refused() {
    let mut to = Writer::new(Vec::new());
    to.file("a", &mut &b"abc"[..]).expect("written");
    let mut bytes = to.finish(|_| Vec::new()).expect("finished");
    // Kind, name, one block, the end mark: then the size's last byte.
    let at = 1 + 2 + 1 + 4 + 3 + 4 + 7;
    assert_eq!(bytes[at], 3, "the size's last byte");
    bytes[at] = 4;
    assert!(
        matches!(read_all(&bytes), Err(ReadError::Changed(_))),
        "a size other than the bytes' is refused"
    );
}

#[test]
fn a_byte_after_the_manifest_is_refused() {
    let (mut bytes, _) = sample();
    bytes.push(0);
    assert!(
        matches!(read_all(&bytes), Err(ReadError::AfterManifest)),
        "the manifest is the end"
    );
}

#[test]
fn an_unknown_record_is_refused() {
    for kind in [0, 5, 255] {
        assert!(
            matches!(read_all(&[kind, 0, 1, b'a']), Err(ReadError::Kind(k)) if k == kind),
            "kind {kind}"
        );
    }
}

#[test]
fn lengths_past_their_bounds_are_refused_before_they_are_read() {
    let mut block = b"\x01\x00\x01a".to_vec();
    block.extend_from_slice(&(BLOCK_MAX as u32 + 1).to_be_bytes());
    assert!(
        matches!(read_all(&block), Err(ReadError::TooLong)),
        "a block"
    );
    let mut manifest = vec![3];
    manifest.extend_from_slice(&u32::MAX.to_be_bytes());
    assert!(
        matches!(read_all(&manifest), Err(ReadError::TooLong)),
        "a manifest"
    );
    assert!(
        matches!(read_all(b"\x01\xff\xff"), Err(ReadError::Path(_))),
        "a path"
    );
}

/// The rules themselves are tested in paths.rs; here, that records are held
/// to them before the sink sees the name.
#[test]
fn a_name_that_breaks_a_rule_never_reaches_the_sink() {
    let mut bytes = b"\x01\x00\x04../a".to_vec();
    bytes.extend_from_slice(&[0; 4 + 8]);
    let mut kept = Kept::default();
    assert!(
        matches!(
            read(&mut &bytes[..], &mut kept),
            Err(ReadError::Path(Broken::NotAPath))
        ),
        "a path out of the directory"
    );
    assert!(kept.files.is_empty(), "no file was begun");
    for kind in [2, 4] {
        assert!(
            matches!(
                read_all(&[kind, 0, 1, b'a']),
                Err(ReadError::Path(Broken::NotSent(_)))
            ),
            "kind {kind} takes back what was not sent"
        );
    }
    assert!(
        matches!(
            Writer::new(Vec::new()).file("a b", &mut &b""[..]),
            Err(WriteError::Path(_))
        ),
        "nor is one written"
    );
}

/// Each record's first byte is marked, and nothing else.
#[test]
fn the_stream_learns_where_every_record_begins() {
    #[derive(Default)]
    struct Marked(Vec<u8>, Vec<usize>);
    impl Write for Marked {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl RecordOut for Marked {
        fn record_begins(&mut self) -> io::Result<()> {
            self.1.push(self.0.len());
            Ok(())
        }
    }
    struct Checks<'a>(&'a [u8], usize, Vec<usize>);
    impl Read for Checks<'_> {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            let n = self.0.read(to)?;
            self.1 += n;
            Ok(n)
        }
    }
    impl RecordIn for Checks<'_> {
        fn record_begins(&mut self) -> io::Result<()> {
            self.2.push(self.1);
            Ok(())
        }
    }
    let mut to = Writer::new(Marked::default());
    to.file("tenants/a/x", &mut &b"abc"[..]).expect("written");
    to.dropped_file("tenants/a/x").expect("written");
    let Marked(bytes, marks) = to.finish(|_| b"{}".to_vec()).expect("finished");
    let kinds: Vec<u8> = marks.iter().map(|&at| bytes[at]).collect();
    assert_eq!(kinds, [FILE, DROPPED, MANIFEST], "each mark is at a record");
    let mut from = Checks(&bytes, 0, Vec::new());
    read(&mut from, &mut Kept::default()).expect("reads");
    assert_eq!(from.2, marks, "the reader finds them at the same places");
}

/// The list's hash binds every name, size and hash, and the order.
#[test]
fn the_list_hash_differs_for_any_other_list() {
    // The writer does not hold its caller to the rules; the reader does.
    let list = |files: &[(&str, &[u8])], dropped: &[&str]| {
        let mut to = Writer::new(Vec::new());
        for (path, content) in files {
            to.file(path, &mut &content[..]).expect("written");
        }
        for path in dropped {
            to.dropped_file(path).expect("written");
        }
        let mut hash = None;
        to.finish(|totals| {
            hash = Some(totals.list_sha384);
            Vec::new()
        })
        .expect("finished");
        hash.expect("asked for")
    };
    let all = [
        list(&[("a", b"1"), ("b", b"2")], &[]),
        list(&[("b", b"2"), ("a", b"1")], &[]),
        list(&[("a", b"1")], &[]),
        list(&[("a", b"2"), ("b", b"2")], &[]),
        list(&[("a", b"1"), ("b", b"2")], &["a"]),
        list(&[], &[]),
    ];
    let distinct: std::collections::BTreeSet<_> = all.iter().collect();
    assert_eq!(distinct.len(), all.len(), "each list has its own hash");
}

#[test]
fn a_source_that_fails_is_told_from_a_stream_that_fails() {
    struct Fails;
    impl Read for Fails {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
    impl RecordOut for Fails {
        fn record_begins(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Write for Fails {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::StorageFull.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    assert!(
        matches!(
            Writer::new(Vec::new()).file("a", &mut Fails),
            Err(WriteError::Source(_))
        ),
        "the file could not be read"
    );
    assert!(
        matches!(
            Writer::new(Fails).file("a", &mut &b"x"[..]),
            Err(WriteError::Stream(_))
        ),
        "the stream could not be written"
    );
}
