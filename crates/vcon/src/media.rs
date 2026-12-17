// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The number of channels of a recording, read from the header of its
//! file, so that a reader can hold a recording dialog's `parties` to it:
//! "Multi-channel recordings MUST have a parties value that is an array of
//! the same size as the number of channels in the recording" (section
//! 4.5.4 of draft-ietf-vcon-vcon-core-05, 4.3.4 of core-04).
//!
//! Four formats are read: WAV (RIFF, RF64 and BW64), FLAC, Ogg (Opus and
//! Vorbis) and MP3 (MPEG audio layer III), with or without an ID3v2 tag
//! before a FLAC or MP3 stream. Only the header is read: no audio is
//! decoded, and of a base64url body only the bytes of the header are
//! decoded. A file of another format, or one whose header is cut short or
//! malformed, has no [`Header`].
//!
//! ```
//! use vcon::media::{Format, header};
//!
//! // A WAV file's RIFF header and fmt chunk: PCM, two channels.
//! let mut wav = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
//! wav.extend_from_slice(&[0x40, 0x1f, 0, 0, 0, 0x7d, 0, 0, 4, 0, 16, 0]);
//! let found = header(&wav).expect("a WAV header");
//! assert_eq!(found.format, Format::Wav, "RIFF and WAVE");
//! assert_eq!(found.channels, 2, "the channel count of the fmt chunk");
//! assert_eq!(header(b"plain text"), None, "no format this module reads");
//! ```

use std::borrow::Cow;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

/// A format whose header this module reads. A later release may add one,
/// so a `match` on it outside this crate needs a wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// WAV: a RIFF, RF64 or BW64 file of form `WAVE`.
    Wav,
    /// FLAC: the native stream, `fLaC` and its STREAMINFO block.
    Flac,
    /// Ogg Opus: an Ogg stream whose first packet is `OpusHead`.
    Opus,
    /// Ogg Vorbis: an Ogg stream whose first packet is the Vorbis
    /// identification header.
    Vorbis,
    /// MP3: MPEG-1, MPEG-2 or MPEG-2.5 audio layer III.
    Mp3,
}

impl Format {
    /// The format's name, such as `WAV`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Format::Wav => "WAV",
            Format::Flac => "FLAC",
            Format::Opus => "Ogg Opus",
            Format::Vorbis => "Ogg Vorbis",
            Format::Mp3 => "MP3",
        }
    }
}

/// What the header of a recording says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Header {
    /// The file's format.
    pub format: Format,
    /// How many channels it has: one or more.
    pub channels: u16,
}

/// The header of the recording `bytes`, when it is of a [`Format`] this
/// module reads and the header is whole and well formed.
#[must_use]
pub fn header(bytes: &[u8]) -> Option<Header> {
    read(&Whole(bytes))
}

/// The header of the recording whose base64url text (section 2 of RFC
/// 7515, no padding) is `text`, decoding only the bytes the header takes.
#[must_use]
pub(crate) fn header_of_base64url(text: &str) -> Option<Header> {
    read(&Base64url(text))
}

/// Whether a recording dialog's `parties` fits a file of `channels`
/// channels, as section 4.5.4 of core-05 (4.3.4 of core-04) requires with
/// MUST: a recording of two or more channels has an array of one entry
/// per channel. **Stricter reading**: one with no `parties` does not fit,
/// since the draft gives the value such a recording "MUST have". Any
/// `parties`, or none, fits a single channel; the draft asks the form of
/// that one with SHOULD ([`single_channel_form`]).
#[must_use]
pub fn parties_fit(parties: Option<&Value>, channels: u16) -> bool {
    channels < 2
        || parties
            .and_then(Value::as_array)
            .is_some_and(|entries| entries.len() == usize::from(channels))
}

/// Whether the `parties` of a single-channel recording has the form
/// section 4.5.4 of core-05 says it should have: an index, or an array of
/// indices. An array that holds an array or `null` is the form of a
/// recording of several channels.
#[must_use]
pub fn single_channel_form(parties: Option<&Value>) -> bool {
    match parties {
        Some(Value::Array(entries)) => entries.iter().all(Value::is_u64),
        _ => true,
    }
}

/// Bytes of a file, read by place.
trait Source {
    /// The `len` bytes from `at`, or `None` when the file ends before.
    fn get(&self, at: usize, len: usize) -> Option<Cow<'_, [u8]>>;
    /// How many bytes the file has.
    fn len(&self) -> usize;
}

/// A file held whole.
struct Whole<'a>(&'a [u8]);

impl Source for Whole<'_> {
    fn get(&self, at: usize, len: usize) -> Option<Cow<'_, [u8]>> {
        self.0.get(at..at.checked_add(len)?).map(Cow::Borrowed)
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

/// A file held as base64url text: four characters stand for three bytes,
/// so the bytes from `at` are decoded from the group that holds them.
struct Base64url<'a>(&'a str);

impl Source for Base64url<'_> {
    fn get(&self, at: usize, len: usize) -> Option<Cow<'_, [u8]>> {
        let end = at.checked_add(len)?;
        if end > self.len() {
            return None;
        }
        let first = at / 3;
        let last = end.div_ceil(3);
        let text = self.0.get(first * 4..(last * 4).min(self.0.len()))?;
        let decoded = URL_SAFE_NO_PAD.decode(text).ok()?;
        let skip = at - first * 3;
        decoded
            .get(skip..skip + len)
            .map(|bytes| Cow::Owned(bytes.to_vec()))
    }

    fn len(&self) -> usize {
        // Every four characters are three bytes; a last group of two or
        // three characters is one or two.
        self.0.len() / 4 * 3 + (self.0.len() % 4).saturating_sub(1)
    }
}

/// The header of the file `source`.
fn read(source: &dyn Source) -> Option<Header> {
    wav(source).or_else(|| ogg(source)).or_else(|| {
        let start = id3_end(source);
        flac(source, start).or_else(|| mp3(source, start))
    })
}

fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

/// The chunks of a WAV file a reader looks through for `fmt `: a file
/// with more before it is not read.
const WAV_CHUNKS: usize = 64;

/// A RIFF (or RF64, BW64) file of form `WAVE`: the channel count is the
/// second field of its `fmt ` chunk.
fn wav(source: &dyn Source) -> Option<Header> {
    let head = source.get(0, 12)?;
    if !matches!(&head[..4], b"RIFF" | b"RF64" | b"BW64") || &head[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12usize;
    for _ in 0..WAV_CHUNKS {
        let chunk = source.get(at, 8)?;
        let size = usize::try_from(u32_le(&chunk, 4)?).ok()?;
        if &chunk[..4] == b"fmt " {
            let fields = source.get(at + 8, 4)?;
            let channels = u16_le(&fields, 2)?;
            return (channels > 0).then_some(Header {
                format: Format::Wav,
                channels,
            });
        }
        // A chunk of odd size is followed by a pad byte.
        at = at
            .checked_add(8)?
            .checked_add(size)?
            .checked_add(size & 1)?;
    }
    None
}

/// Where the audio starts: after an ID3v2 tag, if the file opens with one,
/// and at 0 otherwise.
fn id3_end(source: &dyn Source) -> usize {
    let Some(tag) = source.get(0, 10) else {
        return 0;
    };
    if &tag[..3] != b"ID3"
        || tag[3] == 0xff
        || tag[4] == 0xff
        || tag[6..10].iter().any(|b| b & 0x80 != 0)
    {
        return 0;
    }
    // The size is a 28-bit integer, seven bits to a byte.
    let size = tag[6..10]
        .iter()
        .fold(0usize, |size, byte| (size << 7) | usize::from(*byte));
    let footer = if tag[5] & 0x10 == 0 { 0 } else { 10 };
    10 + size + footer
}

/// A FLAC stream: `fLaC`, then the STREAMINFO metadata block, whose 3-bit
/// field after the 20-bit sample rate is the channel count less one.
fn flac(source: &dyn Source, start: usize) -> Option<Header> {
    let head = source.get(start, 8 + 13)?;
    // STREAMINFO is the first block, type 0, of 34 bytes.
    if &head[..4] != b"fLaC" || head[4] & 0x7f != 0 || head[5..8] != [0, 0, 34] {
        return None;
    }
    Some(Header {
        format: Format::Flac,
        channels: u16::from((head[8 + 12] >> 1) & 0x07) + 1,
    })
}

/// An Ogg stream: the first page, which begins the stream, holds the
/// identification header of its codec, Opus (`OpusHead`, the channel
/// count in byte 9) or Vorbis (`\x01vorbis`, the channel count in byte
/// 11).
fn ogg(source: &dyn Source) -> Option<Header> {
    let page = source.get(0, 27)?;
    if &page[..4] != b"OggS" || page[4] != 0 || page[5] & 0x02 == 0 {
        return None;
    }
    let packet = 27 + usize::from(page[26]);
    let first = source.get(packet, 12)?;
    let (format, channels) = if &first[..8] == b"OpusHead" {
        (Format::Opus, first[9])
    } else if &first[..7] == b"\x01vorbis" {
        (Format::Vorbis, first[11])
    } else {
        return None;
    };
    (channels > 0).then_some(Header {
        format,
        channels: u16::from(channels),
    })
}

/// One MPEG audio layer III frame header.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Frame {
    /// 3 for MPEG-1, 2 for MPEG-2, 0 for MPEG-2.5.
    version: u8,
    sample_rate: u32,
    channels: u16,
    /// The bytes of the frame, its header with them.
    len: usize,
}

/// The bit rates of layer III, in kbit/s, by index: MPEG-1, then MPEG-2
/// and 2.5. Index 0 (free format) and 15 are not read.
const MP3_RATES: [[u32; 15]; 2] = [
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

/// The sample rates, in Hz, by index: MPEG-1, MPEG-2, MPEG-2.5.
const MP3_SAMPLE_RATES: [[u32; 3]; 3] = [
    [44_100, 48_000, 32_000],
    [22_050, 24_000, 16_000],
    [11_025, 12_000, 8_000],
];

fn frame(bytes: &[u8]) -> Option<Frame> {
    let [b0, b1, b2, b3] = [bytes[0], bytes[1], bytes[2], bytes[3]];
    let version = (b1 >> 3) & 0x03;
    let layer = (b1 >> 1) & 0x03;
    let rate = usize::from(b2 >> 4);
    let sampling = usize::from((b2 >> 2) & 0x03);
    // The sync word, a version that is not reserved, layer III, a bit
    // rate and a sample rate of the tables.
    if b0 != 0xff || b1 & 0xe0 != 0xe0 || version == 1 || layer != 1 {
        return None;
    }
    if rate == 0 || rate == 15 || sampling == 3 {
        return None;
    }
    let mpeg1 = version == 3;
    let kbps = MP3_RATES[usize::from(!mpeg1)][rate];
    let sample_rate = MP3_SAMPLE_RATES[match version {
        3 => 0,
        2 => 1,
        _ => 2,
    }][sampling];
    let per_frame = if mpeg1 { 144_000 } else { 72_000 };
    let padding = usize::from((b2 >> 1) & 0x01);
    let len = usize::try_from(per_frame * kbps / sample_rate).ok()? + padding;
    Some(Frame {
        version,
        sample_rate,
        // Channel mode 3 is single channel; stereo, joint stereo and dual
        // channel have two.
        channels: if b3 >> 6 == 3 { 1 } else { 2 },
        len,
    })
}

/// An MP3 stream: a layer III frame header where the audio starts, and,
/// when the file goes on past that frame, a second one of the same
/// version, sample rate and channel count right after it.
fn mp3(source: &dyn Source, start: usize) -> Option<Header> {
    let first = frame(&source.get(start, 4)?)?;
    let next = start.checked_add(first.len)?;
    if next.checked_add(4)? <= source.len() {
        let second = frame(&source.get(next, 4)?)?;
        if (second.version, second.sample_rate, second.channels)
            != (first.version, first.sample_rate, first.channels)
        {
            return None;
        }
    }
    Some(Header {
        format: Format::Mp3,
        channels: first.channels,
    })
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde_json::json;

    use super::{Format, Header, header, header_of_base64url, parties_fit, single_channel_form};

    /// A WAV file of `channels` channels with a `LIST` chunk of odd size
    /// before its `fmt ` chunk, and a little audio.
    fn wav(channels: u16) -> Vec<u8> {
        let mut file = b"RIFF\0\0\0\0WAVE".to_vec();
        file.extend_from_slice(b"LIST\x03\0\0\0abc\0");
        file.extend_from_slice(b"fmt \x10\0\0\0\x01\0");
        file.extend_from_slice(&channels.to_le_bytes());
        file.extend_from_slice(&[0x40, 0x1f, 0, 0, 0, 0x7d, 0, 0, 4, 0, 16, 0]);
        file.extend_from_slice(b"data\x04\0\0\0\0\0\0\0");
        file
    }

    /// A FLAC stream of `channels` channels, behind an ID3v2 tag when
    /// `tagged`.
    fn flac(channels: u8, tagged: bool) -> Vec<u8> {
        let mut file = Vec::new();
        if tagged {
            file.extend_from_slice(b"ID3\x04\0\0\0\0\0\x05hello");
        }
        file.extend_from_slice(b"fLaC\x80\0\0\x22");
        let mut info = [0u8; 34];
        // 44,100 Hz, the channel count less one, 16 bits.
        info[10] = 0x0a;
        info[11] = 0xc4;
        info[12] = 0x40 | ((channels - 1) << 1);
        info[13] = 0xf0;
        file.extend_from_slice(&info);
        file
    }

    /// The first Ogg page of a stream whose first packet is `packet`.
    fn ogg(packet: &[u8]) -> Vec<u8> {
        let mut file = b"OggS\0\x02".to_vec();
        file.extend_from_slice(&[0; 20]);
        file.push(1);
        file.push(u8::try_from(packet.len()).expect("one segment"));
        file.extend_from_slice(packet);
        file
    }

    /// An MP3 stream of two MPEG-1 layer III frames, 128 kbit/s at 44.1
    /// kHz: 417 bytes each. `mode` is the channel mode, 3 for one channel.
    fn mp3(mode: u8) -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, mode << 6];
        frame.resize(417, 0);
        let mut file = frame.clone();
        file.extend_from_slice(&frame);
        file
    }

    fn found(format: Format, channels: u16) -> Option<Header> {
        Some(Header { format, channels })
    }

    #[test]
    fn each_format_tells_its_channel_count_whole_and_in_base64url() {
        let mut opus = b"OpusHead\x01\x06".to_vec();
        opus.extend_from_slice(&[0; 9]);
        let mut vorbis = b"\x01vorbis\0\0\0\0\x01".to_vec();
        vorbis.extend_from_slice(&[0; 18]);
        let cases = [
            (wav(2), found(Format::Wav, 2)),
            (wav(1), found(Format::Wav, 1)),
            (flac(2, false), found(Format::Flac, 2)),
            (flac(8, true), found(Format::Flac, 8)),
            (ogg(&opus), found(Format::Opus, 6)),
            (ogg(&vorbis), found(Format::Vorbis, 1)),
            (mp3(0), found(Format::Mp3, 2)),
            (mp3(3), found(Format::Mp3, 1)),
        ];
        for (file, expected) in cases {
            assert_eq!(header(&file), expected, "whole: {expected:?}");
            let text = URL_SAFE_NO_PAD.encode(&file);
            assert_eq!(
                header_of_base64url(&text),
                expected,
                "decoded from base64url only where the header is: {expected:?}"
            );
        }
    }

    #[test]
    fn a_header_that_is_cut_short_or_malformed_is_not_read() {
        let mut no_channels = wav(2);
        no_channels[34] = 0;
        no_channels[35] = 0;
        let mut mp3_then_noise = mp3(3);
        mp3_then_noise[417] = 0x00;
        let cases: [(&str, Vec<u8>); 7] = [
            ("text", b"hello, world".to_vec()),
            ("a WAV file cut inside its fmt chunk", wav(2)[..35].to_vec()),
            ("a WAV file with no channels", no_channels),
            ("an MP3 frame not followed by another", mp3_then_noise),
            ("a FLAC stream cut short", flac(2, false)[..20].to_vec()),
            (
                "an Ogg page of another codec",
                ogg(b"\x7fFLAC\x01\0\0\0\0\0\0"),
            ),
            ("nothing", Vec::new()),
        ];
        for (what, file) in cases {
            assert_eq!(header(&file), None, "{what}");
            let text = URL_SAFE_NO_PAD.encode(&file);
            assert_eq!(header_of_base64url(&text), None, "{what}, in base64url");
        }
    }

    #[test]
    fn a_body_that_is_not_base64url_has_no_header() {
        assert_eq!(
            header_of_base64url("UklGRg=="),
            None,
            "padding is not base64url"
        );
        assert_eq!(
            header_of_base64url("UklG+g"),
            None,
            "+ is not of its alphabet"
        );
    }

    #[test]
    fn parties_fit_a_recording_of_several_channels_with_one_entry_each() {
        let two = json!([0, [1, 2]]);
        let three = json!([0, null, 1]);
        let one = json!(0);
        assert!(parties_fit(Some(&two), 2), "an entry per channel");
        assert!(parties_fit(Some(&three), 3), "null holds an unused channel");
        assert!(!parties_fit(Some(&two), 3), "one entry short");
        assert!(!parties_fit(Some(&one), 2), "one index for two channels");
        assert!(!parties_fit(None, 2), "no parties for two channels");
        assert!(
            parties_fit(None, 1),
            "a single channel asks nothing with MUST"
        );
        assert!(parties_fit(Some(&two), 1), "nor of the form of its parties");
        assert!(
            single_channel_form(Some(&json!([0, 1]))),
            "the mix of two parties"
        );
        assert!(single_channel_form(Some(&one)), "one party");
        assert!(
            !single_channel_form(Some(&json!([[0, 1]]))),
            "a channel's array"
        );
        assert!(
            !single_channel_form(Some(&json!([null]))),
            "a null placeholder"
        );
    }
}
