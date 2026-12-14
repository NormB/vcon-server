// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Whether each `analysis` entry of a vCon says where it came from: the
//! `dialog` it was derived from and the `vendor` that made it.

use serde_json::{Map, Value};

use crate::read::Sourcing;

/// Whether every entry of `object`'s `analysis` has a source. `object` is
/// an unsigned vCon.
pub(crate) fn sourcing_of(object: &Map<String, Value>) -> Sourcing {
    let dialogs = object
        .get("dialog")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let sourced = match object.get("analysis") {
        None => true,
        Some(Value::Array(entries)) => entries.iter().all(|entry| entry_sourced(entry, dialogs)),
        Some(_) => false,
    };
    if sourced {
        Sourcing::Sourced
    } else {
        Sourcing::Unsourced
    }
}

/// An object with a non-empty string `vendor` and a `dialog` naming
/// entries of the vCon's `dialogs` dialogs (core-04, section 4.5).
fn entry_sourced(entry: &Value, dialogs: usize) -> bool {
    let Value::Object(entry) = entry else {
        return false;
    };
    let vendor = matches!(entry.get("vendor"), Some(Value::String(v)) if !v.is_empty());
    let below = |index: &Value| index.as_u64().is_some_and(|i| i < dialogs as u64);
    let dialog = match entry.get("dialog") {
        Some(Value::Array(indices)) => !indices.is_empty() && indices.iter().all(below),
        Some(index) => below(index),
        None => false,
    };
    vendor && dialog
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
    use crate::read::{Limits, Rejection, sourcing};

    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
    const LIMITS: Limits = Limits::new(1 << 20);

    fn vcon(dialogs: usize, analysis: Value) -> Value {
        let mut vcon = json!({
            "uuid": ID,
            "created_at": "2026-10-23T00:00:00Z",
            "dialog": vec![json!({"type": "text"}); dialogs],
        });
        if !analysis.is_null() {
            vcon["analysis"] = analysis;
        }
        vcon
    }

    fn sourced_by(entry: Value) -> Sourcing {
        sourcing_of(vcon(3, json!([entry])).as_object().expect("an object"))
    }

    fn of(vcon: &Value) -> Sourcing {
        sourcing_of(vcon.as_object().expect("an object"))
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
    fn an_entry_with_a_dialog_index_and_a_vendor_is_sourced() {
        for dialog in [json!(0), json!(2), json!([1]), json!([0, 2]), json!([2, 2])] {
            assert_eq!(
                sourced_by(json!({"type": "summary", "dialog": dialog, "vendor": "acme"})),
                Sourcing::Sourced,
                "dialog {dialog}"
            );
        }
    }

    #[test]
    fn no_analysis_or_an_empty_one_is_sourced() {
        assert_eq!(of(&vcon(0, Value::Null)), Sourcing::Sourced, "no analysis");
        assert_eq!(of(&vcon(0, json!([]))), Sourcing::Sourced, "an empty one");
    }

    #[test]
    fn an_entry_without_a_usable_dialog_is_unsourced() {
        for dialog in [
            Some(json!(3)),
            Some(json!(-1)),
            Some(json!(1.5)),
            Some(json!("0")),
            Some(json!(null)),
            Some(json!([])),
            Some(json!([0, 3])),
            Some(json!([0, "1"])),
            Some(json!({"0": 0})),
            Some(json!(true)),
            None,
        ] {
            let mut entry = json!({"type": "summary", "vendor": "acme"});
            if let Some(dialog) = &dialog {
                entry["dialog"] = dialog.clone();
            }
            assert_eq!(sourced_by(entry), Sourcing::Unsourced, "dialog {dialog:?}");
        }
    }

    #[test]
    fn an_index_must_be_below_the_number_of_dialogs() {
        let entry = json!([{"dialog": 0, "vendor": "acme"}]);
        assert_eq!(
            of(&vcon(0, entry.clone())),
            Sourcing::Unsourced,
            "no dialogs"
        );
        assert_eq!(of(&vcon(1, entry)), Sourcing::Sourced, "one dialog");
        let entry = json!([{"dialog": 1, "vendor": "acme"}]);
        assert_eq!(of(&vcon(1, entry)), Sourcing::Unsourced, "one past the end");
    }

    #[test]
    fn an_entry_without_a_vendor_is_unsourced() {
        for vendor in [
            Some(json!("")),
            Some(json!(7)),
            Some(json!(null)),
            Some(json!(["acme"])),
            None,
        ] {
            let mut entry = json!({"dialog": 0});
            if let Some(vendor) = &vendor {
                entry["vendor"] = vendor.clone();
            }
            assert_eq!(sourced_by(entry), Sourcing::Unsourced, "vendor {vendor:?}");
        }
    }

    #[test]
    fn one_unsourced_entry_among_sourced_ones_is_unsourced() {
        let good = json!({"dialog": 0, "vendor": "acme"});
        let bad = json!({"dialog": 0});
        for analysis in [
            json!([good, bad]),
            json!([bad, good]),
            json!([good, 5, good]),
        ] {
            assert_eq!(
                of(&vcon(1, analysis.clone())),
                Sourcing::Unsourced,
                "{analysis}"
            );
        }
    }

    #[test]
    fn analysis_that_is_not_an_array_of_objects_is_unsourced() {
        for analysis in [
            json!({"dialog": 0, "vendor": "a"}),
            json!("x"),
            json!(1),
            json!([null]),
        ] {
            assert_eq!(
                of(&vcon(1, analysis.clone())),
                Sourcing::Unsourced,
                "{analysis}"
            );
        }
    }

    #[test]
    fn a_signed_vcon_is_judged_by_the_vcon_it_signs_and_gzip_changes_nothing() {
        let bad = vcon(1, json!([{"dialog": 0}])).to_string().into_bytes();
        let good = vcon(1, json!([{"dialog": 0, "vendor": "a"}]))
            .to_string()
            .into_bytes();
        let twice = |inner: &[u8]| signed(&gz(&signed(inner)));
        for (body, want) in [
            (signed(&bad), Sourcing::Unsourced),
            (gz(&signed(&bad)), Sourcing::Unsourced),
            (signed(&gz(&bad)), Sourcing::Unsourced),
            (twice(&bad), Sourcing::Unsourced),
            (signed(&good), Sourcing::Sourced),
            (twice(&good), Sourcing::Sourced),
            (bad.clone(), Sourcing::Unsourced),
            (gz(&bad), Sourcing::Unsourced),
            (good.clone(), Sourcing::Sourced),
        ] {
            assert_eq!(
                sourcing(&body, &LIMITS),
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
        assert_eq!(
            sourcing(&body, &LIMITS),
            Ok(Sourcing::Unreadable),
            "encrypted"
        );
    }

    #[test]
    fn a_body_that_is_not_a_vcon_is_refused_as_inspect_refuses_it() {
        assert_eq!(
            sourcing(b"[]", &LIMITS),
            Err(Rejection::NotJson),
            "not an object"
        );
        assert_eq!(sourcing(b"{}", &LIMITS), Err(Rejection::NoForm), "no form");
        let small = Limits::new(10);
        let body = gz(vcon(1, Value::Null).to_string().as_bytes());
        assert_eq!(
            sourcing(&body, &small),
            Err(Rejection::TooLarge),
            "inflates past the limit"
        );
    }
}
