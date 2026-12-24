// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Encrypted vCons of a tenant the operator gave a decryption key
//! (`[decryption]`): each is opened in memory and the vCon inside is held
//! to the rules of its version, to its `uuid` and to the tenant's checks,
//! and the ciphertext is stored as received; one the key does not open is
//! refused with `undecryptable`.

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{KeySize, PrivateDecryptingKey};
use aws_lc_rs::signature::RsaKeyPair;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use super::tests::pipeline::{Server, server_decrypting};
use crate::access::Scope;
use crate::audit::Actor;
use crate::metrics::Encrypted;
use vcon::decrypt::RsaOaepKey;
use vcon::write::{
    A256CbcHs512, Analysis, Body, Chain, Compression, Content, Party, Rs256, RsaOaep, Vcon,
    encrypt, sign,
};

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16c1f0";

/// A new key pair: the private key the server opens with, and the public
/// key a producer encrypts for.
fn pair() -> (RsaOaepKey, RsaOaep) {
    let private = PrivateDecryptingKey::generate(KeySize::Rsa2048).expect("a new key");
    let spki = private.public_key().as_der().expect("SPKI DER");
    let pkcs8 = private.as_der().expect("PKCS #8 DER");
    (
        RsaOaepKey::from_pkcs8(pkcs8.as_ref()).expect("a 2048-bit key"),
        RsaOaep::from_spki(spki.as_ref()).expect("a 2048-bit key"),
    )
}

/// `v` signed with a new key.
fn signed(v: &Vcon) -> Vec<u8> {
    let key = RsaKeyPair::generate(KeySize::Rsa2048).expect("a new key");
    let pkcs8 = key.as_der().expect("PKCS #8 DER");
    let signer = Rs256::from_pkcs8(
        pkcs8.as_ref(),
        Chain::X5c(vec![vec![0x30, 0x03, 0x02, 0x01, 0x05]]),
    )
    .expect("a 2048-bit key");
    sign(
        v,
        "2026-10-27T01:00:00Z".parse().expect("RFC 3339"),
        Compression::None,
        &[&signer],
    )
    .expect("signed")
}

/// A 0.5.0 vCon of [`UUID`] with one party.
fn vcon() -> Vcon {
    let mut v = Vcon::new(
        UUID.parse().expect("test uuid"),
        "2026-10-27T00:00:00Z".parse().expect("RFC 3339"),
    );
    v.add_party(Party::new().tel("+15555550100"));
    v
}

/// `v`, signed, encrypted for `to`.
fn sealed(v: &Vcon, to: &RsaOaep) -> Vec<u8> {
    encrypt(
        &signed(v),
        Compression::None,
        &A256CbcHs512::new(),
        &[to],
        vcon::read::Limits::new(1 << 20),
    )
    .expect("encrypted")
}

async fn post(s: &Server, body: Vec<u8>) -> (u16, Value, Vec<u8>) {
    let answer = s
        .client()
        .post(s.url("/vcons"))
        .bearer_auth(s.key(&[Scope::Write]))
        .header("content-type", "application/vcon")
        .body(body)
        .send()
        .await
        .expect("an answer");
    let status = answer.status().as_u16();
    let bytes = answer.bytes().await.expect("a body").to_vec();
    let document = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, document, bytes)
}

async fn stored(s: &Server) -> Vec<u8> {
    s.client()
        .get(s.url(&format!("/vcons/{UUID}")))
        .bearer_auth(s.key(&[Scope::Read]))
        .send()
        .await
        .expect("an answer")
        .bytes()
        .await
        .expect("a body")
        .to_vec()
}

#[tokio::test]
async fn a_vcon_the_tenants_key_opens_is_checked_and_stored_as_received() {
    let (key, to) = pair();
    let s = server_decrypting(&[], key).await;
    let body = sealed(&vcon(), &to);
    let (status, _, _) = post(&s, body.clone()).await;
    assert_eq!(status, 201, "the vCon inside keeps every rule");
    assert_eq!(
        stored(&s).await,
        body,
        "the ciphertext is stored as received"
    );
    assert_eq!(
        s.tenants
            .metrics()
            .encrypted_count(Encrypted::StoredUnchecked),
        0,
        "it was checked, so it is not counted as stored unchecked"
    );
}

#[tokio::test]
async fn the_tenants_checks_run_on_the_vcon_inside() {
    let (key, to) = pair();
    let s = server_decrypting(&[], key).await;
    s.tenants
        .set_settings(
            Actor::Cli,
            s.tenant,
            &json!({"analysis_sources": "require"}),
        )
        .expect("a setting");
    let mut v = vcon();
    v.add_analysis(Analysis::new(
        "summary",
        "Example",
        Content::Inline(Body::Text("renewal".to_owned())),
    ));
    let (status, document, _) = post(&s, sealed(&v, &to)).await;
    assert_eq!(
        status, 422,
        "an analysis inside names no dialog: {document}"
    );
    assert_eq!(
        document["type"], "https://vcon-server.com/problems/analysis-unsourced",
        "the tenant's check of the vCon inside"
    );
    assert_eq!(
        s.tenants
            .metrics()
            .encrypted_count(Encrypted::StoredUnchecked),
        0,
        "nothing stored"
    );
}

#[tokio::test]
async fn a_vcon_sealed_for_another_key_is_undecryptable_and_audited() {
    let (key, _) = pair();
    let (_, to_other) = pair();
    let s = server_decrypting(&[], key).await;
    let (status, document, bytes) = post(&s, sealed(&vcon(), &to_other)).await;
    assert_eq!(status, 422, "refused: {document}");
    assert_eq!(
        document["type"], "https://vcon-server.com/problems/undecryptable",
        "the problem"
    );
    assert!(
        document["detail"]
            .as_str()
            .is_some_and(|d| d.contains("no recipient is one this key opens")),
        "the detail says why: {document}"
    );
    assert!(
        !String::from_utf8_lossy(&bytes).contains("+15555550100"),
        "nothing of the vCon inside"
    );
    assert_eq!(
        s.tenant_log("create").len(),
        1,
        "the refusal is in the audit log"
    );
}

#[tokio::test]
async fn a_tag_that_does_not_authenticate_is_undecryptable() {
    let (key, to) = pair();
    let s = server_decrypting(&[], key).await;
    let mut changed: Value = serde_json::from_slice(&sealed(&vcon(), &to)).expect("JSON");
    changed["tag"] = Value::String(URL_SAFE_NO_PAD.encode([0_u8; 32]));
    let (status, document, _) = post(&s, changed.to_string().into_bytes()).await;
    assert_eq!(status, 422, "refused: {document}");
    assert_eq!(
        document["detail"],
        "The operator gave the tenant a decryption key, and the encrypted vCon was not \
         opened with it: the ciphertext is not authentic under its content key.",
        "the detail"
    );
}

/// The key opens this vCon, but its `crit` is where nothing protects it.
#[tokio::test]
async fn a_jwe_with_a_crit_is_undecryptable() {
    let (key, to) = pair();
    let s = server_decrypting(&[], key).await;
    let mut changed: Value = serde_json::from_slice(&sealed(&vcon(), &to)).expect("JSON");
    changed["unprotected"]["crit"] = json!(["uuid"]);
    let (status, document, _) = post(&s, changed.to_string().into_bytes()).await;
    assert_eq!(status, 422, "refused: {document}");
    assert_eq!(
        document["type"], "https://vcon-server.com/problems/undecryptable",
        "the problem"
    );
    assert_eq!(
        document["detail"],
        "The operator gave the tenant a decryption key, and the encrypted vCon was not \
         opened with it: its crit is not as RFC 7516 says.",
        "the detail"
    );
}

#[tokio::test]
async fn refuse_still_refuses_with_a_key() {
    let (key, to) = pair();
    let s = server_decrypting(&[], key).await;
    s.tenants
        .set_settings(Actor::Cli, s.tenant, &json!({"encrypted_vcons": "refuse"}))
        .expect("a setting");
    let (status, document, _) = post(&s, sealed(&vcon(), &to)).await;
    assert_eq!(status, 422, "refused");
    assert_eq!(
        document["type"], "https://vcon-server.com/problems/encrypted-refused",
        "the tenant's setting wins over the key"
    );
}
