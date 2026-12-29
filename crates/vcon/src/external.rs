// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The files a vCon refers to by `url` (section 2.4 of
//! draft-ietf-vcon-vcon-core-05 and of core-04), and what a reader that
//! fetches one checks of it.
//!
//! This crate fetches nothing. A caller that fetches the file of a
//! [`Reference`] hands its bytes and the `Content-Type` of the HTTPS
//! response to [`Reference::check`], which holds them to the rules of the
//! vCon's version that only the file can judge:
//!
//! - `2.4-integrity`: each `content_hash` of SHA-512, SHA-384 or SHA-256
//!   is the hash of the file, and there is at least one (**stricter
//!   reading**: a file no hash of these covers is refused, since its
//!   integrity cannot be checked);
//! - `4.5.5-url-type` and `4.6.6-url-type` (`4.3.8-url-type` and
//!   `4.4.5-url-type` of core-04): a dialog or an attachment with no
//!   `mediatype` was answered with a `Content-Type`;
//! - `4.5.4-channels` (`4.3.4-channels` of core-04): a recording of two or
//!   more channels has a `parties` of one entry per channel
//!   ([`crate::media`]).
//!
//! What the draft asks with SHOULD of the file is answered as warnings: an
//! analysis with no `mediatype` answered with no `Content-Type`
//! (`4.7.6-should-url-type`), the form of the `parties` of a
//! single-channel recording (`4.5.4-should-single-channel`), and, as a
//! note of this crate, a recording in a format whose channels it cannot
//! count (`4.5.4-channels-unread`).
//!
//! ```
//! use serde_json::{Value, json};
//! use vcon::external::references;
//! use vcon::rules::Version;
//! use vcon::write::ContentHash;
//!
//! let file = b"a transcript";
//! let vcon = json!({
//!     "vcon": "0.5.0",
//!     "attachments": [{
//!         "url": "https://example.com/t.txt",
//!         "content_hash": ContentHash::sha512(file).as_str(),
//!     }]
//! });
//! let Value::Object(vcon) = vcon else { unreachable!() };
//! let found = references(&vcon, Version::V0_5_0);
//! assert_eq!(found.len(), 1, "one file");
//! assert_eq!(found[0].url(), "https://example.com/t.txt", "its url");
//! assert!(found[0].check(file, Some("text/plain")).is_ok(), "its hash and its type");
//! let broken = found[0].check(b"another", Some("text/plain")).expect_err("not that file");
//! assert_eq!(broken.rule, "2.4-integrity", "the hash differs");
//! assert_eq!(broken.at.to_string(), "/attachments/0/content_hash", "where");
//! let untyped = found[0].check(file, None).expect_err("no mediatype, no Content-Type");
//! assert_eq!(untyped.rule, "4.6.6-url-type", "an attachment's type is told somewhere");
//! ```

use serde_json::{Map, Value};

use crate::media;
use crate::rules::{Kind, Location, Version, Violation};
use crate::write::Digests;

/// What holds a `url`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// A `recording` dialog.
    Recording,
    /// Another dialog.
    Dialog,
    Attachment,
    Analysis,
    /// The link to a prior vCon: `redacted_from`, `amended_from`, and in
    /// core-04 `redacted`, `amended`.
    Link,
}

/// A file a vCon refers to by `url`: of a dialog, an attachment, an
/// analysis, or the link to a prior vCon.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Reference {
    url: String,
    version: Version,
    holder: Holder,
    /// The object that has the `url`.
    at: Location,
    hashes: Vec<String>,
    mediatype: bool,
    parties: Option<Value>,
}

/// The arrays whose elements may refer to a file, and what each holds.
const HOLDERS: [(&str, Holder); 3] = [
    ("dialog", Holder::Dialog),
    ("attachments", Holder::Attachment),
    ("analysis", Holder::Analysis),
];

/// Every file the unsigned vCon `vcon`, which keeps the rules of
/// `version`, refers to by a `url` that is a string: of each dialog,
/// attachment and analysis in order, then of the link to a prior vCon.
#[must_use]
pub fn references(vcon: &Map<String, Value>, version: Version) -> Vec<Reference> {
    let links: [&'static str; 2] = match version {
        Version::V0_4_0 => ["redacted", "amended"],
        _ => ["redacted_from", "amended_from"],
    };
    let mut found = Vec::new();
    for (array, holder) in HOLDERS {
        let Some(Value::Array(items)) = vcon.get(array) else {
            continue;
        };
        for (i, object) in items.iter().enumerate() {
            let holder = if holder == Holder::Dialog
                && object.get("type").and_then(Value::as_str) == Some("recording")
            {
                Holder::Recording
            } else {
                holder
            };
            found.extend(reference(
                object,
                version,
                holder,
                Location::element(array, i),
            ));
        }
    }
    for link in links {
        if let Some(object) = vcon.get(link) {
            found.extend(reference(
                object,
                version,
                Holder::Link,
                Location::top(link),
            ));
        }
    }
    found
}

fn reference(object: &Value, version: Version, holder: Holder, at: Location) -> Option<Reference> {
    let url = object.get("url")?.as_str()?;
    let hashes = match object.get("content_hash") {
        Some(Value::String(token)) => vec![token.clone()],
        Some(Value::Array(tokens)) => tokens
            .iter()
            .filter_map(|token| token.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    Some(Reference {
        url: url.to_owned(),
        version,
        holder,
        at,
        hashes,
        mediatype: object.get("mediatype").is_some(),
        parties: (holder == Holder::Recording)
            .then(|| object.get("parties").cloned())
            .flatten(),
    })
}

/// The ids of the rules [`Reference::check`] holds a file to, and of its
/// warnings, by version; each with what it requires.
const STATED: &[(Version, &str, &str)] = &[
    (
        Version::V0_5_0,
        "2.4-integrity",
        "The file at a url has the content_hash beside it: each hash of SHA-512, \
         SHA-384 or SHA-256 is the hash of its bytes. Stricter reading: a file that no \
         hash of these covers is refused, since its integrity cannot be checked.",
    ),
    (
        Version::V0_5_0,
        "4.5.5-url-type",
        "A dialog's mediatype is present when the HTTPS response for its url has no \
         Content-Type.",
    ),
    (
        Version::V0_5_0,
        "4.6.6-url-type",
        "An attachment's mediatype is present when the HTTPS response for its url has \
         no Content-Type.",
    ),
    (
        Version::V0_5_0,
        "4.7.6-should-url-type",
        "An analysis's mediatype SHOULD be present when the HTTPS response for its url \
         has no Content-Type.",
    ),
    (
        Version::V0_4_0,
        "2.4-integrity",
        "The file at a url has the content_hash beside it: each hash of SHA-512, \
         SHA-384 or SHA-256 is the hash of its bytes. Stricter reading: a file that no \
         hash of these covers is refused, since its integrity cannot be checked.",
    ),
    (
        Version::V0_4_0,
        "4.3.8-url-type",
        "A dialog's mediatype is present when the HTTPS response for its url has no \
         Content-Type.",
    ),
    (
        Version::V0_4_0,
        "4.4.5-url-type",
        "An attachment's mediatype is present when the HTTPS response for its url has \
         no Content-Type.",
    ),
];

/// What the rule `id` of `version` that only a fetched file can judge
/// requires, for [`crate::rules::stated`].
pub(crate) fn stated(version: Version, id: &str) -> Option<&'static str> {
    STATED
        .iter()
        .find(|(of, rule, _)| *of == version && *rule == id)
        .map(|(_, _, text)| *text)
}

impl Reference {
    /// The URL of the file.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where the `url` member is: `Display` writes it as a JSON Pointer
    /// (RFC 6901), such as `/dialog/0/url`.
    #[must_use]
    pub fn at(&self) -> Location {
        self.at.key("url")
    }

    fn broken(&self, rule: &'static str, kind: Kind, member: &'static str) -> Violation {
        Violation {
            rule,
            version: self.version,
            kind,
            at: self.at.key(member),
        }
    }

    /// Holds `bytes`, the file fetched from [`Reference::url`], and
    /// `content_type`, the `Content-Type` of the HTTPS response (`None`
    /// when it had none), to the rules of the vCon's version that only
    /// the file can judge, and answers the warnings for what the draft
    /// asks of it with SHOULD.
    ///
    /// # Errors
    ///
    /// The first rule the file breaks: `2.4-integrity`, then the rule on
    /// `mediatype`, then the rule on the channels of a recording.
    pub fn check(
        &self,
        bytes: &[u8],
        content_type: Option<&str>,
    ) -> Result<Vec<Violation>, Violation> {
        if !self.hashes_match(bytes) {
            return Err(self.broken("2.4-integrity", Kind::Content, "content_hash"));
        }
        let mut warnings = Vec::new();
        let untyped = !self.mediatype && content_type.is_none_or(|given| given.trim().is_empty());
        let v4 = self.version == Version::V0_4_0;
        if untyped {
            match self.holder {
                Holder::Recording | Holder::Dialog => {
                    let rule = if v4 {
                        "4.3.8-url-type"
                    } else {
                        "4.5.5-url-type"
                    };
                    return Err(self.broken(rule, Kind::Mediatype, "mediatype"));
                }
                Holder::Attachment => {
                    let rule = if v4 {
                        "4.4.5-url-type"
                    } else {
                        "4.6.6-url-type"
                    };
                    return Err(self.broken(rule, Kind::Mediatype, "mediatype"));
                }
                Holder::Analysis if !v4 => {
                    warnings.push(self.broken(
                        "4.7.6-should-url-type",
                        Kind::Mediatype,
                        "mediatype",
                    ));
                }
                Holder::Analysis | Holder::Link => {}
            }
        }
        if self.holder == Holder::Recording {
            let parties = self.parties.as_ref();
            match media::header(bytes) {
                Some(found) if !media::parties_fit(parties, found.channels) => {
                    let rule = if v4 {
                        "4.3.4-channels"
                    } else {
                        "4.5.4-channels"
                    };
                    return Err(self.broken(rule, Kind::Dialog, "parties"));
                }
                Some(found) => {
                    if !v4 && found.channels == 1 && !media::single_channel_form(parties) {
                        warnings.push(self.broken(
                            "4.5.4-should-single-channel",
                            Kind::Dialog,
                            "parties",
                        ));
                    }
                }
                None => {
                    let rule = if v4 {
                        "4.3.4-channels-unread"
                    } else {
                        "4.5.4-channels-unread"
                    };
                    warnings.push(self.broken(rule, Kind::Dialog, "url"));
                }
            }
        }
        Ok(warnings)
    }

    /// Whether at least one `content_hash` is of an algorithm this crate
    /// computes, and each such one is the hash of `bytes`.
    fn hashes_match(&self, bytes: &[u8]) -> bool {
        let mut digests = Digests::of(bytes);
        let mut computed = false;
        let all = self.hashes.iter().all(|token| {
            let matches = digests.matches(token);
            computed |= matches.is_some();
            matches != Some(false)
        });
        all && computed
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde_json::{Value, json};

    use super::references;
    use crate::rules::Version;
    use crate::write::ContentHash;

    fn object(value: Value) -> serde_json::Map<String, Value> {
        let Value::Object(map) = value else {
            panic!("an object")
        };
        map
    }

    /// A WAV file of `channels` channels.
    fn wav(channels: u16) -> Vec<u8> {
        let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        file.extend_from_slice(&channels.to_le_bytes());
        file.extend_from_slice(&[0x40, 0x1f, 0, 0, 0, 0x7d, 0, 0, 4, 0, 16, 0]);
        file
    }

    fn recording(file: &[u8], parties: &Value, version: Version) -> super::Reference {
        let vcon = object(json!({
            "dialog": [{
                "type": "recording",
                "url": "https://example.com/r.wav",
                "content_hash": ContentHash::sha512(file).as_str(),
                "mediatype": "audio/x-wav",
                "parties": parties,
            }]
        }));
        references(&vcon, version).remove(0)
    }

    #[test]
    fn a_recording_of_two_channels_needs_an_entry_per_channel() {
        let file = wav(2);
        let fits = recording(&file, &json!([0, 1]), Version::V0_5_0);
        assert_eq!(
            fits.check(&file, None),
            Ok(Vec::new()),
            "two entries, no warning"
        );
        let short = recording(&file, &json!([0]), Version::V0_5_0);
        let broken = short
            .check(&file, None)
            .expect_err("one entry for two channels");
        assert_eq!(broken.rule, "4.5.4-channels", "core-05's rule");
        assert_eq!(broken.at.to_string(), "/dialog/0/parties", "at parties");
        let old = recording(&file, &json!(0), Version::V0_4_0);
        let broken = old
            .check(&file, None)
            .expect_err("an index for two channels");
        assert_eq!(broken.rule, "4.3.4-channels", "core-04's section");
    }

    #[test]
    fn a_single_channel_or_an_unread_format_gives_a_warning() {
        let file = wav(1);
        let channel_form = recording(&file, &json!([[0, 1]]), Version::V0_5_0);
        let warned = channel_form.check(&file, None).expect("taken");
        let rules: Vec<_> = warned.iter().map(|w| w.rule).collect();
        assert_eq!(
            rules,
            ["4.5.4-should-single-channel"],
            "the form a SHOULD asks"
        );
        let text = b"not audio".to_vec();
        let unread = recording(&text, &json!([0, 1]), Version::V0_5_0);
        let warned = unread.check(&text, None).expect("taken");
        assert_eq!(
            warned[0].rule, "4.5.4-channels-unread",
            "channels not counted"
        );
        assert_eq!(warned[0].at.to_string(), "/dialog/0/url", "at the url");
    }

    #[test]
    fn every_known_hash_must_match_and_one_must_be_known() {
        let file = b"bytes";
        let sha256 = format!(
            "sha256-{}",
            URL_SAFE_NO_PAD.encode(crate::write::digest("sha256", file).expect("sha256"))
        );
        let cases = [
            (json!(sha256), true, "a SHA-256 hash that matches"),
            (
                json!([sha256, "md5-AAAA"]),
                true,
                "an unknown algorithm beside it",
            ),
            (json!("md5-AAAA"), false, "no hash this crate computes"),
            (
                json!([sha256, ContentHash::sha512(b"other").as_str()]),
                false,
                "one of two differs",
            ),
        ];
        for (hashes, taken, what) in cases {
            let vcon = object(json!({
                "attachments": [{"url": "https://example.com/a", "content_hash": hashes}],
                "redacted_from": {"uuid": "x", "url": "https://example.com/v", "content_hash": hashes}
            }));
            let found = references(&vcon, Version::V0_5_0);
            assert_eq!(found.len(), 2, "the attachment and the link: {what}");
            assert_eq!(
                found[1].at().to_string(),
                "/redacted_from/url",
                "the link's url: {what}"
            );
            for one in found {
                assert_eq!(one.check(file, Some("text/plain")).is_ok(), taken, "{what}");
            }
        }
    }

    #[test]
    fn a_missing_type_is_refused_for_a_dialog_and_warned_for_an_analysis() {
        let file = b"text";
        let hash = ContentHash::sha512(file);
        let vcon = object(json!({
            "dialog": [{"type": "text", "url": "https://e.com/d", "content_hash": hash.as_str()}],
            "analysis": [{"type": "summary", "url": "https://e.com/a", "content_hash": hash.as_str()}],
        }));
        let found = references(&vcon, Version::V0_5_0);
        let broken = found[0]
            .check(file, Some(" "))
            .expect_err("an empty Content-Type");
        assert_eq!(broken.rule, "4.5.5-url-type", "a dialog needs its type");
        assert_eq!(
            found[0].check(file, Some("text/plain")),
            Ok(Vec::new()),
            "typed"
        );
        let warned = found[1].check(file, None).expect("an analysis is taken");
        assert_eq!(warned[0].rule, "4.7.6-should-url-type", "with a warning");
        for (version, id) in [
            (Version::V0_5_0, "2.4-integrity"),
            (Version::V0_5_0, "4.6.6-url-type"),
            (Version::V0_4_0, "4.4.5-url-type"),
        ] {
            assert!(
                crate::rules::stated(version, id).is_some(),
                "{id} of {version} is stated"
            );
        }
    }

    #[test]
    fn an_analysis_of_0_4_0_may_leave_its_type_out() {
        let file = b"text";
        let vcon = object(json!({
            "analysis": [{"url": "https://e.com/a", "content_hash": ContentHash::sha512(file).as_str()}],
        }));
        let found = references(&vcon, Version::V0_4_0);
        assert_eq!(
            found[0].check(file, None),
            Ok(Vec::new()),
            "only core-05 asks for it"
        );
    }

    #[test]
    fn a_channel_of_nobody_is_no_fault_in_a_recording_of_two_channels() {
        let file = wav(2);
        for parties in [json!([0, null]), json!([[0, 1], 1])] {
            assert_eq!(
                recording(&file, &parties, Version::V0_5_0).check(&file, None),
                Ok(Vec::new()),
                "the form of a recording of several channels: {parties}"
            );
        }
    }

    #[test]
    fn the_links_to_a_prior_vcon_are_those_of_the_version() {
        let link = |name: &str| json!({"url": format!("https://e.com/{name}")});
        let names = ["redacted", "amended", "redacted_from", "amended_from"];
        let vcon = object(names.iter().map(|name| (*name, link(name))).collect());
        for (version, expected) in [
            (Version::V0_4_0, ["/redacted/url", "/amended/url"]),
            (Version::V0_5_0, ["/redacted_from/url", "/amended_from/url"]),
        ] {
            let found: Vec<String> = references(&vcon, version)
                .iter()
                .map(|reference| reference.at().to_string())
                .collect();
            assert_eq!(found, expected, "the files a vCon of {version} refers to");
        }
    }
}
