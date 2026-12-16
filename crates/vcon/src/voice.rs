// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Whether each audio recording of a vCon says how it was captured: the
//! `voice_signal` convention's codec and sampling rate (the page
//! `voice-signal` of the website).

use serde_json::{Map, Value};

use crate::read::Voice;
use crate::rules::{Version, stored_version};

/// The name of the convention as an extension: what a vCon that uses it
/// lists in `extensions`.
const EXTENSION: &str = "voice_signal";

/// Whether every audio recording dialog of `object` has its capture signal
/// and, in a vCon of 0.5.0, whether the vCon lists the convention it uses.
/// `object` is an unsigned vCon. A `dialog` that is no array has no
/// recordings to judge.
pub(crate) fn voice_of(object: &Map<String, Value>) -> Voice {
    if stored_version(object) == Version::V0_5_0 && uses(object) && !lists(object) {
        return Voice::Unspecified;
    }
    let Some(Value::Array(dialogs)) = object.get("dialog") else {
        return Voice::Specified;
    };
    if dialogs
        .iter()
        .all(|dialog| !audio(dialog) || signal(dialog))
    {
        Voice::Specified
    } else {
        Voice::Unspecified
    }
}

/// Whether a dialog of the vCon has the `voice_signal` member. The
/// member a party may have under the convention is not looked at: the
/// server reads no speaker.
fn uses(object: &Map<String, Value>) -> bool {
    matches!(object.get("dialog"), Some(Value::Array(dialogs))
        if dialogs.iter().any(|dialog| dialog.get(EXTENSION).is_some()))
}

/// Whether `extensions` lists the convention (core-05 4.1.3: it "MUST
/// contain the list of names of all vCon extensions which define any
/// parameters" the vCon uses).
fn lists(object: &Map<String, Value>) -> bool {
    matches!(object.get("extensions"), Some(Value::Array(names))
        if names.iter().any(|name| name == EXTENSION))
}

/// A dialog of type `recording` whose media type is `audio/*`: its
/// `mediatype`, or `mimetype`, the name older vCons use, where there is no
/// `mediatype`. A media type is case-insensitive and may carry parameters
/// (`audio/ogg; codecs=opus`).
fn audio(dialog: &Value) -> bool {
    let Value::Object(dialog) = dialog else {
        return false;
    };
    let recording = matches!(dialog.get("type"), Some(Value::String(t)) if t == "recording");
    let audio = matches!(
        dialog.get("mediatype").or_else(|| dialog.get("mimetype")),
        Some(Value::String(m)) if m.get(..6).is_some_and(|head| head.eq_ignore_ascii_case("audio/"))
    );
    recording && audio
}

/// A `voice_signal` object with a non-blank string `codec` and a positive
/// whole `sampling_rate_hz`.
fn signal(dialog: &Value) -> bool {
    let Some(Value::Object(signal)) = dialog.get("voice_signal") else {
        return false;
    };
    let codec = matches!(signal.get("codec"), Some(Value::String(c)) if !c.trim().is_empty());
    let rate = signal
        .get("sampling_rate_hz")
        .and_then(Value::as_u64)
        .is_some_and(|hz| hz > 0);
    codec && rate
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use serde_json::json;

    use super::*;
    use crate::read::{Limits, Rejection, voice};

    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
    const LIMITS: Limits = Limits::new(1 << 20);

    fn vcon(dialog: Value) -> Value {
        json!({
            "uuid": ID,
            "created_at": "2026-10-23T00:00:00Z",
            "dialog": dialog,
        })
    }

    fn recording(mediatype: Value, signal: Value) -> Value {
        let mut dialog = json!({"type": "recording", "parties": [0, 1]});
        if !mediatype.is_null() {
            dialog["mediatype"] = mediatype;
        }
        if !signal.is_null() {
            dialog["voice_signal"] = signal;
        }
        dialog
    }

    fn of(vcon: &Value) -> Voice {
        voice_of(vcon.as_object().expect("an object"))
    }

    fn judged(mediatype: Value, signal: Value) -> Voice {
        of(&vcon(json!([recording(mediatype, signal)])))
    }

    fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(bytes).expect("compress");
        e.finish().expect("finish")
    }

    fn signed(payload: &[u8]) -> Vec<u8> {
        json!({
            "payload": URL_SAFE_NO_PAD.encode(payload),
            "signatures": [{"header": {"uuid": ID}, "protected": "", "signature": ""}]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn an_audio_recording_with_a_codec_and_a_rate_is_specified() {
        for signal in [
            json!({"codec": "AMR-WB", "sampling_rate_hz": 16000}),
            json!({"codec": "opus", "sampling_rate_hz": 48000, "channels": 2}),
            json!({"codec": "PCMU", "sampling_rate_hz": 8000, "note": "extra"}),
        ] {
            assert_eq!(
                judged(json!("audio/ogg"), signal.clone()),
                Voice::Specified,
                "{signal}"
            );
        }
    }

    #[test]
    fn a_vcon_of_0_5_0_that_uses_the_convention_lists_it_in_extensions() {
        let signal = json!({"codec": "opus", "sampling_rate_hz": 48000});
        let with = |version: &str, extensions: Value| {
            let mut vcon = vcon(json!([recording(json!("audio/ogg"), signal.clone())]));
            vcon["vcon"] = json!(version);
            if !extensions.is_null() {
                vcon["extensions"] = extensions;
            }
            of(&vcon)
        };
        for listed in [json!(["voice_signal"]), json!(["other", "voice_signal"])] {
            assert_eq!(
                with("0.5.0", listed.clone()),
                Voice::Specified,
                "{listed} names the convention"
            );
        }
        for unlisted in [
            Value::Null,
            json!([]),
            json!(["other"]),
            json!("voice_signal"),
            json!(["VOICE_SIGNAL"]),
        ] {
            assert_eq!(
                with("0.5.0", unlisted.clone()),
                Voice::Unspecified,
                "extensions {unlisted} does not list voice_signal"
            );
            assert_eq!(
                with("0.4.0", unlisted.clone()),
                Voice::Specified,
                "a vCon of 0.4.0 is not asked for the entry ({unlisted})"
            );
        }
        let plain = json!({
            "vcon": "0.5.0",
            "uuid": ID,
            "created_at": "2026-10-23T00:00:00Z",
            "parties": [{"name": "A"}],
        });
        assert_eq!(
            of(&plain),
            Voice::Specified,
            "a vCon that does not use the convention lists nothing"
        );
    }

    #[test]
    fn an_audio_recording_without_a_usable_codec_or_rate_is_unspecified() {
        for (what, signal) in [
            ("no entry", Value::Null),
            ("not an object", json!("AMR-WB")),
            (
                "an array",
                json!([{"codec": "opus", "sampling_rate_hz": 48000}]),
            ),
            ("an empty object", json!({})),
            ("no codec", json!({"sampling_rate_hz": 16000})),
            ("no rate", json!({"codec": "opus"})),
            (
                "an empty codec",
                json!({"codec": "", "sampling_rate_hz": 16000}),
            ),
            (
                "a blank codec",
                json!({"codec": "  ", "sampling_rate_hz": 16000}),
            ),
            (
                "a codec that is no string",
                json!({"codec": 7, "sampling_rate_hz": 16000}),
            ),
            (
                "a rate of zero",
                json!({"codec": "opus", "sampling_rate_hz": 0}),
            ),
            (
                "a negative rate",
                json!({"codec": "opus", "sampling_rate_hz": -8000}),
            ),
            (
                "a fractional rate",
                json!({"codec": "opus", "sampling_rate_hz": 16000.5}),
            ),
            (
                "a rate in text",
                json!({"codec": "opus", "sampling_rate_hz": "16000"}),
            ),
            (
                "a null rate",
                json!({"codec": "opus", "sampling_rate_hz": null}),
            ),
        ] {
            assert_eq!(
                judged(json!("audio/wav"), signal),
                Voice::Unspecified,
                "{what}"
            );
        }
    }

    #[test]
    fn the_entry_is_asked_of_audio_recordings_only() {
        for (what, dialog) in [
            (
                "a text dialog",
                json!({"type": "text", "mediatype": "audio/wav"}),
            ),
            (
                "a video recording",
                recording(json!("video/mp4"), Value::Null),
            ),
            (
                "a recording with no mediatype",
                recording(Value::Null, Value::Null),
            ),
            (
                "a recording of plain text",
                recording(json!("text/plain"), Value::Null),
            ),
            (
                "a mediatype that is no string",
                recording(json!(5), Value::Null),
            ),
            (
                "a recording-set",
                json!({"type": "recording-set", "mediatype": "audio/wav"}),
            ),
            (
                "an incomplete dialog",
                json!({"type": "incomplete", "mediatype": "audio/wav"}),
            ),
            ("a transfer", json!({"type": "transfer"})),
            ("a dialog that is no object", json!("audio/wav")),
            ("no type", json!({"mediatype": "audio/wav"})),
        ] {
            assert_eq!(of(&vcon(json!([dialog]))), Voice::Specified, "{what}");
        }
        assert_eq!(of(&vcon(json!([]))), Voice::Specified, "no dialog");
        assert_eq!(
            of(&json!({"uuid": ID, "created_at": "2026-10-23T00:00:00Z"})),
            Voice::Specified,
            "no dialog member"
        );
        assert_eq!(
            of(&json!({"uuid": ID, "dialog": {"type": "recording"}})),
            Voice::Specified,
            "a dialog that is no array is not this check's to refuse"
        );
    }

    #[test]
    fn a_media_type_is_audio_whatever_its_case_or_parameters() {
        for mediatype in [
            "audio/x-wav",
            "AUDIO/OGG",
            "Audio/Ogg",
            "audio/ogg; codecs=opus",
            "audio/AMR-WB",
        ] {
            assert_eq!(
                judged(json!(mediatype), Value::Null),
                Voice::Unspecified,
                "{mediatype}"
            );
        }
        for mediatype in [
            "audio",
            "audiobook/x",
            "xaudio/wav",
            " audio/wav",
            "application/audio",
        ] {
            assert_eq!(
                judged(json!(mediatype), Value::Null),
                Voice::Specified,
                "{mediatype} is not an audio type"
            );
        }
    }

    #[test]
    fn mimetype_names_the_media_type_only_where_mediatype_is_absent() {
        let bare = |extra: Value| {
            let mut dialog = json!({"type": "recording", "parties": [0]});
            for (name, value) in extra.as_object().expect("an object") {
                dialog[name] = value.clone();
            }
            of(&vcon(json!([dialog])))
        };
        assert_eq!(
            bare(json!({"mimetype": "audio/x-wav"})),
            Voice::Unspecified,
            "the name older vCons use"
        );
        assert_eq!(
            bare(json!({"mediatype": "text/plain", "mimetype": "audio/x-wav"})),
            Voice::Specified,
            "mediatype wins when it is there"
        );
        assert_eq!(
            bare(json!({"mediatype": null, "mimetype": "audio/x-wav"})),
            Voice::Specified,
            "a mediatype that is null is still mediatype"
        );
    }
    #[test]
    fn one_bare_recording_among_specified_ones_is_unspecified() {
        let good = recording(
            json!("audio/wav"),
            json!({"codec": "opus", "sampling_rate_hz": 48000}),
        );
        let bad = recording(json!("audio/wav"), Value::Null);
        let text = json!({"type": "text"});
        for dialog in [
            json!([good, bad]),
            json!([bad, good]),
            json!([text, good, bad]),
        ] {
            assert_eq!(of(&vcon(dialog.clone())), Voice::Unspecified, "{dialog}");
        }
        assert_eq!(
            of(&vcon(json!([good, text, good]))),
            Voice::Specified,
            "all have it"
        );
    }

    #[test]
    fn a_signed_vcon_is_judged_by_the_vcon_it_signs_and_gzip_changes_nothing() {
        let bad = vcon(json!([recording(json!("audio/wav"), Value::Null)]))
            .to_string()
            .into_bytes();
        let good = vcon(json!([recording(
            json!("audio/wav"),
            json!({"codec": "opus", "sampling_rate_hz": 48000})
        )]))
        .to_string()
        .into_bytes();
        let twice = |inner: &[u8]| signed(&gz(&signed(inner)));
        for (body, want) in [
            (signed(&bad), Voice::Unspecified),
            (gz(&signed(&bad)), Voice::Unspecified),
            (signed(&gz(&bad)), Voice::Unspecified),
            (twice(&bad), Voice::Unspecified),
            (signed(&good), Voice::Specified),
            (twice(&good), Voice::Specified),
            (bad.clone(), Voice::Unspecified),
            (gz(&bad), Voice::Unspecified),
            (good.clone(), Voice::Specified),
        ] {
            assert_eq!(
                voice(&body, &LIMITS),
                Ok(want),
                "{}",
                String::from_utf8_lossy(&body)
            );
        }
    }

    #[test]
    fn an_encrypted_vcon_cannot_be_read() {
        let body = json!({
            "unprotected": {"uuid": ID},
            "recipients": [],
            "ciphertext": "",
            "iv": "",
            "tag": "",
            "protected": ""
        })
        .to_string()
        .into_bytes();
        assert_eq!(voice(&body, &LIMITS), Ok(Voice::Unreadable), "encrypted");
    }

    #[test]
    fn a_body_that_is_not_a_vcon_is_refused_as_inspect_refuses_it() {
        assert_eq!(
            voice(b"[]", &LIMITS),
            Err(Rejection::NotJson),
            "not an object"
        );
        assert_eq!(voice(b"{}", &LIMITS), Err(Rejection::NoForm), "no form");
        let small = Limits::new(10);
        let body = gz(vcon(json!([])).to_string().as_bytes());
        assert_eq!(
            voice(&body, &small),
            Err(Rejection::TooLarge),
            "inflates past the limit"
        );
    }
}
