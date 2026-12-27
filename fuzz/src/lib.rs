// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What the fuzz targets share: the limits and supported extensions they
//! inspect with, the ways they wrap an input, and the result each wrapping
//! must give. The targets are in `fuzz_targets/`.

use std::collections::BTreeSet;
use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::write::GzEncoder;
use vcon::Form;
use vcon::read::{Inspection, Limits, Rejection};

pub mod http;

/// The inflation limit the vCon targets inspect with: small, so a body
/// that passes it is quick to find and quick to run.
pub const LIMITS: Limits = Limits::new(64 << 10);

/// The one extension the targets' server supports.
pub const SUPPORTED: &str = "example-extension";

/// The supported extensions, as `inspect` takes them.
pub fn supported() -> BTreeSet<String> {
    BTreeSet::from([SUPPORTED.to_owned()])
}

/// A uuid no input is expected to carry, for a header that must differ.
pub const OTHER_UUID: &str = "00000000-0000-8000-8000-000000000000";

/// `data` gzipped.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(data).expect("writing to a Vec");
    encoder.finish().expect("writing to a Vec")
}

/// A JWS in general JSON serialization whose payload is `payload`, with one
/// signature whose header carries `header_uuid` if given. The signature has
/// the members the reader asks of one: `alg` in the protected header, a
/// chain in `header`, and a `signature`. None is a real one: the reader
/// verifies nothing.
pub fn jws(payload: &[u8], header_uuid: Option<&str>) -> Vec<u8> {
    let header = match header_uuid {
        Some(uuid) => serde_json::json!({ "x5c": ["Yw=="], "uuid": uuid }),
        None => serde_json::json!({ "x5c": ["Yw=="] }),
    };
    serde_json::json!({
        "payload": URL_SAFE_NO_PAD.encode(payload),
        "signatures": [{
            "header": header,
            "protected": URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256"}"#),
            "signature": "cw",
        }],
    })
    .to_string()
    .into_bytes()
}

/// An encrypted vCon whose `unprotected` member is `unprotected`, spliced
/// in as JSON text, so the input decides what that member is. The other
/// members are those the reader asks of a JWE, with `alg` and `enc` in the
/// protected header, so an `unprotected` that names neither is read for
/// its uuid.
pub fn jwe(unprotected: &[u8]) -> Vec<u8> {
    let mut body = format!(
        r#"{{"protected":"{}","iv":"aXY","ciphertext":"Y3Q","tag":"dGFn","recipients":[{{"encrypted_key":"aw"}}],"unprotected":"#,
        URL_SAFE_NO_PAD.encode(br#"{"alg":"RSA-OAEP","enc":"A256CBC-HS512"}"#)
    )
    .into_bytes();
    body.extend_from_slice(unprotected);
    body.push(b'}');
    body
}

/// Whether a body and the same body gzipped were read alike. Gzip is
/// transparent, except where the body is itself gzip (only one layer is
/// inflated before the JSON is read) or either run reached the inflation
/// limit (the gzipped body spends part of its budget on the outer layer).
pub fn gzip_agrees(
    body: &[u8],
    plain: &Result<Inspection, Rejection>,
    gzipped: &Result<Inspection, Rejection>,
) -> bool {
    let too_large = |r: &Result<Inspection, Rejection>| r == &Err(Rejection::TooLarge);
    if body.starts_with(&[0x1f, 0x8b]) || too_large(plain) || too_large(gzipped) {
        return true;
    }
    let expected = match plain {
        Ok(found) => {
            let mut gzipped = found.clone();
            gzipped.gzip = true;
            Ok(gzipped)
        }
        Err(other) => Err(other.clone()),
    };
    read(gzipped) == read(&expected)
}

/// What was read of a body, without its warnings: a gzipped body with no
/// media type, and a signature's headers, have warnings of their own.
fn read(found: &Result<Inspection, Rejection>) -> Result<Inspection, Rejection> {
    found.clone().map(|mut found| {
        found.warnings.clear();
        found
    })
}

/// How many signed layers `body` has: JWS objects one inside the other,
/// from the body (inflated if gzip) to what the innermost payload holds.
pub fn signed_layers(body: &[u8]) -> usize {
    let mut text = inflated(body);
    let mut layers = 0;
    while let Ok(serde_json::Value::Object(object)) = serde_json::from_slice(&text) {
        let (Some(serde_json::Value::String(payload)), true) =
            (object.get("payload"), object.contains_key("signatures"))
        else {
            break;
        };
        let Ok(bytes) = URL_SAFE_NO_PAD.decode(payload) else {
            break;
        };
        layers += 1;
        text = inflated(&bytes);
    }
    layers
}

/// `data` inflated if it starts as gzip does, else as it is.
fn inflated(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if data.starts_with(&[0x1f, 0x8b])
        && flate2::read::MultiGzDecoder::new(data)
            .read_to_end(&mut out)
            .is_ok()
    {
        return out;
    }
    data.to_vec()
}

/// Whether a JWS whose payload is `payload` was read as `payload` was read
/// as a body of its own. The payload is read as a body is, with the same
/// budget, except that it must hold a signed or unsigned vCon, that every
/// header uuid must be its uuid, and that a payload already at the signed
/// layer limit is one layer past it once signed.
pub fn signed_agrees(
    payload: &[u8],
    plain: &Result<Inspection, Rejection>,
    header_uuid: Option<&str>,
    signed: &Result<Inspection, Rejection>,
) -> bool {
    let expected = match plain {
        Ok(found) if found.form == Form::Encrypted => Err(Rejection::BadPayload),
        // Signing adds a layer, so a payload at the limit is one past it.
        Ok(found)
            if found.form == Form::Signed
                && signed_layers(payload) == vcon::read::MAX_SIGNED_LAYERS =>
        {
            Err(Rejection::TooDeep)
        }
        Ok(found) => match header_uuid {
            Some(text) if vcon::parse_uuid(text) != Some(found.uuid) => {
                Err(Rejection::UuidMismatch)
            }
            _ => {
                let mut signed = found.clone();
                signed.form = Form::Signed;
                signed.gzip = false;
                Ok(signed)
            }
        },
        // BadJwe and TooManyRecipients are given by an encrypted body only,
        // which is no payload.
        Err(
            Rejection::NotJson
            | Rejection::NoForm
            | Rejection::AmbiguousForm
            | Rejection::BadJwe
            | Rejection::TooManyRecipients(_),
        ) => Err(Rejection::BadPayload),
        // An encrypted payload is refused before its uuid is read, so a
        // body refused for its uuid may be refused otherwise when signed.
        Err(Rejection::MissingUuid | Rejection::BadUuid) => return true,
        // A signed body and an encrypted one are both refused for these;
        // only the encrypted one is refused otherwise as a payload.
        Err(refused @ (Rejection::MissingAlgorithm | Rejection::RepeatedHeaderParameter)) => {
            return signed == &Err(refused.clone()) || signed == &Err(Rejection::BadPayload);
        }
        Err(other) => Err(other.clone()),
    };
    read(signed) == read(&expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    fn inspect(body: &[u8]) -> Result<Inspection, Rejection> {
        vcon::read::inspect(body, None, &LIMITS, &supported())
    }

    fn unsigned() -> Vec<u8> {
        format!(
            r#"{{"vcon":"0.5.0","uuid":"{ID}","created_at":"2026-10-25T00:00:00Z","parties":[]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn a_gzipped_body_is_read_as_the_body() {
        let bodies = [
            unsigned(),
            b"not json".to_vec(),
            br#"{"uuid":"x"}"#.to_vec(),
            jws(&unsigned(), Some(ID)),
            jwe(format!(r#"{{"uuid":"{ID}"}}"#).as_bytes()),
        ];
        for body in bodies {
            let (plain, gzipped) = (inspect(&body), inspect(&gzip(&body)));
            assert!(gzip_agrees(&body, &plain, &gzipped));
        }
    }

    #[test]
    fn a_gzipped_body_read_otherwise_disagrees() {
        let body = unsigned();
        let plain = inspect(&body);
        let mut other = plain.clone().expect("unsigned");
        other.gzip = false;
        assert!(!gzip_agrees(&body, &plain, &Ok(other)));
        assert!(!gzip_agrees(&body, &plain, &Err(Rejection::NotJson)));
        assert!(!gzip_agrees(
            b"x",
            &Err(Rejection::NotJson),
            &Err(Rejection::NoForm)
        ));
    }

    #[test]
    fn gzip_is_not_compared_where_it_may_differ() {
        let gz = gzip(&unsigned());
        assert!(gzip_agrees(&gz, &inspect(&gz), &Err(Rejection::NotJson)));
        let ok = inspect(&unsigned());
        assert!(gzip_agrees(&unsigned(), &ok, &Err(Rejection::TooLarge)));
        assert!(gzip_agrees(b"{}", &Err(Rejection::TooLarge), &ok));
    }

    #[test]
    fn a_signed_payload_is_read_as_the_payload() {
        let encrypted = jwe(format!(r#"{{"uuid":"{ID}"}}"#).as_bytes());
        let cases: [(Vec<u8>, Option<&str>); 10] = [
            (unsigned(), None),
            (unsigned(), Some(ID)),
            (unsigned(), Some(OTHER_UUID)),
            (unsigned(), Some("not a uuid")),
            (jws(&unsigned(), None), Some(ID)),
            (gzip(&unsigned()), None),
            (b"[]".to_vec(), None),
            (b"{}".to_vec(), None),
            (br#"{"uuid":"a","uuid":"b"}"#.to_vec(), None),
            (encrypted, None),
        ];
        for (payload, header) in cases {
            let (plain, signed) = (inspect(&payload), inspect(&jws(&payload, header)));
            assert!(signed_agrees(&payload, &plain, header, &signed));
        }
    }

    #[test]
    fn a_signed_payload_read_otherwise_disagrees() {
        let plain = inspect(&unsigned());
        let signed = inspect(&jws(&unsigned(), None));
        assert!(!signed_agrees(
            &unsigned(),
            &plain,
            Some(OTHER_UUID),
            &signed
        ));
        assert!(!signed_agrees(&unsigned(), &plain, None, &plain));
        assert!(!signed_agrees(
            b"x",
            &Err(Rejection::NotJson),
            None,
            &Err(Rejection::NotJson)
        ));
        assert!(!signed_agrees(
            b"x",
            &Err(Rejection::DuplicateKey),
            None,
            &Err(Rejection::BadPayload)
        ));
    }

    #[test]
    fn a_payload_refused_for_its_jose_members_is_read_by_its_form() {
        let no_chain =
            br#"{"payload":"e30","signatures":[{"header":{"alg":"RS256"},"signature":"cw"}]}"#;
        let no_enc = jwe(br#"{"alg":"dir"}"#.as_slice())
            .iter()
            .map(|&b| b as char)
            .collect::<String>()
            .replace(
                &URL_SAFE_NO_PAD.encode(br#"{"alg":"RSA-OAEP","enc":"A256CBC-HS512"}"#),
                &URL_SAFE_NO_PAD.encode(br#"{"kid":"a"}"#),
            )
            .into_bytes();
        let cases: [(&[u8], Rejection, Rejection); 3] = [
            (no_chain, Rejection::MissingChain, Rejection::MissingChain),
            (&no_enc, Rejection::MissingAlgorithm, Rejection::BadPayload),
            (
                br#"{"ciphertext":"","recipients":[]}"#,
                Rejection::BadJwe,
                Rejection::BadPayload,
            ),
        ];
        for (payload, alone, as_payload) in cases {
            let (plain, signed) = (inspect(payload), inspect(&jws(payload, None)));
            assert_eq!(plain, Err(alone), "the payload as a body of its own");
            assert_eq!(signed, Err(as_payload), "the payload once signed");
            assert!(
                signed_agrees(payload, &plain, None, &signed),
                "the two answers agree"
            );
        }
        assert!(
            !signed_agrees(
                b"x",
                &Err(Rejection::MissingAlgorithm),
                None,
                &Err(Rejection::MissingChain)
            ),
            "another refusal of the signed body disagrees"
        );
    }

    #[test]
    fn a_signed_payload_refused_for_its_uuid_is_not_compared() {
        for refused in [Rejection::MissingUuid, Rejection::BadUuid] {
            assert!(signed_agrees(
                b"x",
                &Err(refused),
                None,
                &Err(Rejection::BadPayload)
            ));
        }
    }

    /// `layers` signed layers around an unsigned vCon, each payload gzipped.
    fn nested(layers: usize) -> Vec<u8> {
        (0..layers).fold(unsigned(), |body, _| jws(&gzip(&body), None))
    }

    #[test]
    fn a_payload_at_the_layer_limit_is_too_deep_once_signed() {
        // Past the targets' small inflation limit, so read with a large one.
        let big = Limits::new(1 << 30);
        let read = |body: &[u8]| vcon::read::inspect(body, None, &big, &supported());
        let payload = nested(vcon::read::MAX_SIGNED_LAYERS);
        let (plain, signed) = (read(&payload), read(&jws(&payload, None)));
        assert_eq!(plain.as_ref().map(|found| found.form), Ok(Form::Signed));
        assert_eq!(signed, Err(Rejection::TooDeep));
        assert!(signed_agrees(&payload, &plain, None, &signed));
        assert!(signed_agrees(&payload, &plain, Some(OTHER_UUID), &signed));
        let shallower = nested(vcon::read::MAX_SIGNED_LAYERS - 1);
        let plain = read(&shallower);
        assert!(!signed_agrees(
            &shallower,
            &plain,
            None,
            &Err(Rejection::TooDeep)
        ));
        assert!(signed_agrees(
            &shallower,
            &plain,
            None,
            &read(&jws(&shallower, None))
        ));
    }

    #[test]
    fn signed_layers_are_counted_through_gzip() {
        assert_eq!(signed_layers(&unsigned()), 0);
        assert_eq!(signed_layers(&nested(3)), 3);
        assert_eq!(signed_layers(&gzip(&nested(3))), 3);
        assert_eq!(signed_layers(&jws(&jws(&unsigned(), None), None)), 2);
    }

    #[test]
    fn a_jwe_carries_the_unprotected_member() {
        let found = inspect(&jwe(format!(r#"{{"uuid":"{ID}"}}"#).as_bytes())).expect("encrypted");
        assert_eq!(found.form, Form::Encrypted);
        // The uuid is read from `unprotected`, so it shows the member is there.
        assert_eq!(
            found.uuid,
            ID.parse::<uuid::Uuid>().expect("uuid"),
            "only the unprotected member holds this uuid"
        );
    }
}
