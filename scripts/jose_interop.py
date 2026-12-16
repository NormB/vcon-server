#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The vcon crate's JOSE algorithms, checked with a JOSE library it does
not use.

  jose_interop.py run EXAMPLE

The `aws-lc` feature of the vcon crate signs with RS256 and encrypts with
RSA-OAEP and A256CBC-HS512 (core-05 6.2.2, 6.3.1, 6.3.3), made with AWS-LC.
This script makes, with the `cryptography` package, a 2048-bit RS256 key
with a self-signed certificate for vcon.example.com and two 2048-bit
RSA-OAEP recipient keys, alice and bob; runs EXAMPLE (the crate's
`jose_interop` example) on a directory holding them; and checks what it
wrote with jwcrypto:

  signed.json, signed-gzip.json   alg is RS256 in the protected header and
                                  in no other (core-05 6.2.2), and no
                                  name is in both headers; jwcrypto
                                  verifies the RS256 signature
                                  under the key of the certificate in x5c,
                                  which is the one made here; the payload
                                  is vcon.json (gunzipped when cty is
                                  application/vcon+gzip) and the header's
                                  uuid is its uuid; jwcrypto's own RS256
                                  of the same signing input is the same
                                  bytes (RSASSA-PKCS1-v1_5 is
                                  deterministic)
  encrypted.json,                 each recipient entry, alone, opens with
  encrypted-gzip.json             that recipient's key (alg RSA-OAEP, enc
                                  A256CBC-HS512), and the whole JWE with
                                  either key, to signed.json (gunzipped
                                  when cty says so); the unprotected uuid
                                  is the vCon's
  each with one byte changed      jwcrypto refuses it: the signature, the
                                  payload, the ciphertext and the tag

joserfc is not used: it reads no General JWE JSON Serialization without a
`protected` member, and the crate's encrypted form has none (RFC 7516 7.2.1:
the member is absent when the protected header is empty).

Exit 0 when every check passed; 1 naming each check that failed; 2 when
the example could not be run.

Run with: python3 -I scripts/jose_interop.py run EXAMPLE, in a venv
holding scripts/jose-requirements.txt (pinned with hashes), after
`cargo build -p vcon --features aws-lc --example jose_interop`; EXAMPLE
is then target/debug/examples/jose_interop. CI's jose-interop job runs
it; scripts/test_jose_interop.py tests its rules without jwcrypto.
"""

from __future__ import annotations

import base64
import datetime
import gzip
import json
import pathlib
import subprocess
import sys
import tempfile

USAGE = "usage: jose_interop.py run EXAMPLE"
PLAIN = "application/vcon"
GZIP = "application/vcon+gzip"
B64URL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"


class Failed(Exception):
    """One check did not hold."""


def b64url_decode(text: str) -> bytes:
    """base64url without padding (RFC 7515 2), as JOSE writes it."""
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def unpacked(cty: str, data: bytes) -> bytes:
    """The vCon bytes inside a payload or plaintext marked `cty`."""
    if cty == GZIP:
        return gzip.decompress(data)
    if cty == PLAIN:
        return data
    raise Failed(f"cty is {cty!r}, not {PLAIN} or {GZIP}")


def tampered(text: str) -> str:
    """`text`, base64url, with its first character replaced by another,
    so the bytes it decodes to differ in their first byte."""
    if not text:
        raise ValueError("nothing to change")
    first = B64URL.index(text[0])
    return B64URL[first ^ 0x20] + text[1:]


def flattened(jwe: dict, i: int) -> dict:
    """Recipient `i` of a General JWE JSON Serialization as a Flattened one
    (RFC 7516 7.2.2), so it opens with that recipient's key alone."""
    recipient = jwe["recipients"][i]
    one = {k: v for k, v in jwe.items() if k != "recipients"}
    one["header"] = recipient["header"]
    one["encrypted_key"] = recipient["encrypted_key"]
    return one


def make_keys(directory: pathlib.Path):
    """The signer's key and certificate and the two recipients' keys, made
    and written as the example reads them. Returns the private keys."""
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives import serialization as s
    from cryptography.hazmat.primitives.asymmetric import rsa
    from cryptography.x509.oid import NameOID

    def new():
        return rsa.generate_private_key(public_exponent=65537, key_size=2048)

    signer, alice, bob = new(), new(), new()
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "vcon.example.com")])
    start = datetime.datetime(2026, 10, 27, tzinfo=datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(name)
        .issuer_name(name)
        .public_key(signer.public_key())
        .serial_number(1)
        .not_valid_before(start)
        .not_valid_after(start + datetime.timedelta(days=1))
        .sign(signer, hashes.SHA256())
    )
    pkcs8 = signer.private_bytes(s.Encoding.DER, s.PrivateFormat.PKCS8, s.NoEncryption())
    (directory / "signer.pk8").write_bytes(pkcs8)
    (directory / "signer.cer").write_bytes(cert.public_bytes(s.Encoding.DER))
    for label, key in (("alice", alice), ("bob", bob)):
        spki = key.public_key().public_bytes(s.Encoding.DER, s.PublicFormat.SubjectPublicKeyInfo)
        (directory / f"{label}.spki").write_bytes(spki)
    return signer, cert, {"alice": alice, "bob": bob}


def check_headers(name: str, protected: dict, header: dict) -> None:
    """core-05 6.2.2 of one signature: `alg` is RS256 in the protected
    header, where the signature covers it, and no name is in both."""
    if protected.get("alg") != "RS256":
        raise Failed(f"{name}: the protected alg is {protected.get('alg')!r}")
    both = sorted(set(protected) & set(header))
    if both:
        raise Failed(f"{name}: in both headers: {', '.join(both)}")


def refused(attempt) -> bool:
    """Whether jwcrypto raised on `attempt`."""
    try:
        attempt()
    except Exception:  # noqa: BLE001 - any refusal of jwcrypto's counts
        return True
    return False


def check_signed(directory, name, signer, cert, vcon) -> None:
    from cryptography import x509
    from cryptography.hazmat.primitives import serialization as s
    from jwcrypto import jwk, jws
    from jwcrypto.jwa import JWA

    text = (directory / name).read_text()
    body = json.loads(text)
    (entry,) = body["signatures"]
    header = entry["header"]
    protected = json.loads(b64url_decode(entry["protected"]))
    check_headers(name, protected, header)
    x5c = header.get("x5c") or []
    if [base64.b64decode(c) for c in x5c] != [cert.public_bytes(s.Encoding.DER)]:
        raise Failed(f"{name}: x5c is not the signer's certificate")
    in_x5c = x509.load_der_x509_certificate(base64.b64decode(x5c[0]))
    token = jws.JWS()
    token.deserialize(text)
    token.verify(jwk.JWK.from_pyca(in_x5c.public_key()), alg="RS256")
    if unpacked(protected.get("cty"), token.payload) != vcon:
        raise Failed(f"{name}: the payload is not vcon.json")
    if header.get("uuid") != json.loads(vcon)["uuid"]:
        raise Failed(f"{name}: the header uuid is not the vCon's")
    signing_input = f"{entry['protected']}.{body['payload']}".encode()
    theirs = JWA.signing_alg("RS256").sign(jwk.JWK.from_pyca(signer), signing_input)
    if theirs != b64url_decode(entry["signature"]):
        raise Failed(f"{name}: jwcrypto's RS256 of the same input differs")
    public = jwk.JWK.from_pyca(signer.public_key())
    for member in ("signature", "payload"):
        changed = json.loads(text)
        target = changed["signatures"][0] if member == "signature" else changed
        target[member] = tampered(target[member])

        def verify(changed=changed):
            t = jws.JWS()
            t.deserialize(json.dumps(changed))
            t.verify(public, alg="RS256")

        if not refused(verify):
            raise Failed(f"{name}: jwcrypto verified it with the {member} changed")


def check_encrypted(directory, name, recipients, signed, uuid) -> None:
    from jwcrypto import jwe, jwk

    text = (directory / name).read_text()
    body = json.loads(text)
    unprotected = body["unprotected"]
    if unprotected.get("enc") != "A256CBC-HS512":
        raise Failed(f"{name}: enc is {unprotected.get('enc')!r}")
    if unprotected.get("uuid") != uuid:
        raise Failed(f"{name}: the unprotected uuid is not the vCon's")
    if "protected" in body:
        raise Failed(f"{name}: has a protected member")
    labels = list(recipients)
    if len(body["recipients"]) != len(labels):
        raise Failed(f"{name}: {len(body['recipients'])} recipients, not {len(labels)}")

    def opened(serialized, key):
        token = jwe.JWE()
        token.deserialize(serialized)
        token.decrypt(jwk.JWK.from_pyca(key))
        return unpacked(unprotected.get("cty"), token.plaintext)

    for i, label in enumerate(labels):
        alg = body["recipients"][i]["header"].get("alg")
        if alg != "RSA-OAEP":
            raise Failed(f"{name}: {label}'s alg is {alg!r}")
        if opened(json.dumps(flattened(body, i)), recipients[label]) != signed:
            raise Failed(f"{name}: {label}'s entry does not open to signed.json")
        if opened(text, recipients[label]) != signed:
            raise Failed(f"{name}: the JWE does not open to signed.json with {label}'s key")
    for member in ("ciphertext", "tag"):
        changed = dict(body, **{member: tampered(body[member])})
        if not refused(lambda changed=changed: opened(json.dumps(changed), recipients[labels[0]])):
            raise Failed(f"{name}: jwcrypto opened it with the {member} changed")


def run(example: str) -> int:
    with tempfile.TemporaryDirectory(prefix="jose-interop-") as scratch:
        directory = pathlib.Path(scratch)
        signer, cert, recipients = make_keys(directory)
        try:
            subprocess.run([example, str(directory)], check=True)
        except (OSError, subprocess.CalledProcessError) as e:
            print(f"jose_interop: the example did not run: {e}", file=sys.stderr)
            return 2
        vcon = (directory / "vcon.json").read_bytes()
        signed = (directory / "signed.json").read_bytes()
        uuid = json.loads(vcon)["uuid"]
        checks = [
            (name, lambda name=name: check_signed(directory, name, signer, cert, vcon))
            for name in ("signed.json", "signed-gzip.json")
        ] + [
            (name, lambda name=name: check_encrypted(directory, name, recipients, signed, uuid))
            for name in ("encrypted.json", "encrypted-gzip.json")
        ]
        failures = []
        for name, check in checks:
            try:
                check()
            except Exception as e:  # noqa: BLE001 - each failure is named
                failures.append(f"{name}: {type(e).__name__}: {e}")
            else:
                print(f"jose_interop: {name}: jwcrypto agrees")
    for failure in failures:
        print(f"jose_interop: FAILED {failure}", file=sys.stderr)
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[0] != "run":
        print(USAGE, file=sys.stderr)
        return 2
    return run(argv[1])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
