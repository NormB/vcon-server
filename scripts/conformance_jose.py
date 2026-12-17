#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The JOSE of the conformance vectors, checked with jwcrypto.

  conformance_jose.py run [SUITE]

SUITE is a suite's directory; with none, every directory of conformance/
that has a manifest.json is checked. For each vector of a suite's manifest
in the signed form (`payload` and `signatures`), jwcrypto verifies every
signature under the key of its header's `x5c` certificate, which must be
keys/signer.pem, or under keys/signer.pem's key when the header has no
`x5c`; for each one in the encrypted form (`ciphertext`), jwcrypto opens
it with keys/recipient.jwk, and keys/recipient.pem, where a suite has
one, must hold the same key. A vector whose defect is not in its JOSE
(`signed-payload-not-a-vcon` has a payload that is not JSON, yet a valid
signature) is still checked: only its signature and its decryption are.
A vector with the members of both forms (`signed-and-encrypted`) is
checked as signed; its `ciphertext` is no JWE.

A vector whose entry says `"jose_defect": true` breaks a rule of JWS or
JWE itself (no `alg`, `alg` of `none`, a header parameter in two places),
and jwcrypto must refuse it: the vector fails when jwcrypto takes it.

Exit 0 when every vector passed; 1 naming each one that failed.

Run with the venv of scripts/jose-requirements.txt.
"""

import base64
import json
import sys
from pathlib import Path

from cryptography import x509
from jwcrypto import jwe, jwk, jws

ROOT = Path(__file__).resolve().parent.parent


def b64url(text: str) -> bytes:
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def check_signed(doc: dict, signer: x509.Certificate) -> None:
    for entry in doc["signatures"]:
        header = dict(entry.get("header", {}))
        if "protected" in entry:
            header.update(json.loads(b64url(entry["protected"])))
        chain = header.get("x5c")
        if chain:
            cert = x509.load_der_x509_certificate(base64.b64decode(chain[0]))
            if cert != signer:
                raise ValueError("x5c is not keys/signer.pem")
        else:
            cert = signer
        token = jws.JWS()
        token.deserialize(json.dumps({"payload": doc["payload"], **entry}))
        token.verify(jwk.JWK.from_pyca(cert.public_key()))


def check_encrypted(doc: dict, key: jwk.JWK) -> None:
    token = jwe.JWE()
    token.deserialize(json.dumps(doc), key=key)
    if not token.payload:
        raise ValueError("empty plaintext")


def suites() -> list[Path]:
    """Every suite of conformance/, in name order."""
    return sorted(p.parent for p in (ROOT / "conformance").glob("*/manifest.json"))


def run(suite: Path) -> tuple[int, list[str]]:
    """The number of vectors of `suite` checked, and a line for each one
    that failed."""
    manifest = json.loads((suite / "manifest.json").read_text())
    signer = x509.load_pem_x509_certificate((suite / "keys/signer.pem").read_bytes())
    recipient = jwk.JWK(**json.loads((suite / "keys/recipient.jwk").read_text()))
    failed, checked = [], 0
    pem = suite / "keys/recipient.pem"
    if pem.exists() and jwk.JWK.from_pem(pem.read_bytes()).thumbprint() != recipient.thumbprint():
        failed.append(f"{suite.name}: keys/recipient.pem is not the key of keys/recipient.jwk")
    for vector in manifest["vectors"]:
        name = f"{suite.name}/{vector['id']}"
        defect = vector.get("jose_defect") is True
        try:
            doc = json.loads((suite / vector["file"]).read_bytes())
        except ValueError:
            doc = None
        if not isinstance(doc, dict) or not ("payload" in doc and "signatures" in doc or "ciphertext" in doc):
            if defect:
                failed.append(f"{name}: marked jose_defect, yet it is neither signed nor encrypted")
            continue
        checked += 1
        try:
            if "payload" in doc and "signatures" in doc:
                check_signed(doc, signer)
            else:
                check_encrypted(doc, recipient)
        except Exception as e:  # noqa: BLE001 - every JOSE failure is reported by name
            if not defect:
                failed.append(f"{name}: {type(e).__name__}: {e}")
            continue
        if defect:
            failed.append(f"{name}: marked jose_defect, yet jwcrypto takes it")
    return checked, failed


def main(argv: list[str]) -> int:
    if not argv or argv[0] != "run" or len(argv) > 2:
        print(__doc__, file=sys.stderr)
        return 2
    chosen = [Path(argv[1])] if len(argv) == 2 else suites()
    failed, checked = [], 0
    for suite in chosen:
        count, lines = run(suite)
        if not count:
            lines.append(f"{suite.name}: no signed or encrypted vector")
        checked += count
        failed.extend(lines)
    for line in failed:
        print(f"conformance-jose: {line}", file=sys.stderr)
    print(f"conformance-jose: {checked - len(failed)} of {checked} JOSE checks passed in {len(chosen)} suite(s)")
    return 1 if failed or not checked else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
