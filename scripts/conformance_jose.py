#!/usr/bin/env python3
"""The JOSE of the conformance vectors, checked with jwcrypto.

  conformance_jose.py run [SUITE]

For each vector of SUITE's manifest (default conformance/core-04) in the
signed form (`payload` and `signatures`), jwcrypto verifies every
signature under the key of its header's `x5c` certificate, which must be
keys/signer.pem, or under keys/signer.pem's key when the header has no
`x5c`; for each one in the encrypted form (`ciphertext`), jwcrypto opens
it with keys/recipient.jwk. A vector whose JOSE is the defect it tests
(`signed-payload-not-a-vcon` has a payload that is not JSON, yet a valid
signature) is still checked: only its signature and its decryption are.
A vector with the members of both forms (`signed-and-encrypted`) is
checked as signed; its `ciphertext` is no JWE.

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


def run(suite: Path) -> int:
    manifest = json.loads((suite / "manifest.json").read_text())
    signer = x509.load_pem_x509_certificate((suite / "keys/signer.pem").read_bytes())
    recipient = jwk.JWK(**json.loads((suite / "keys/recipient.jwk").read_text()))
    failed, checked = [], 0
    for vector in manifest["vectors"]:
        try:
            doc = json.loads((suite / vector["file"]).read_bytes())
        except ValueError:
            continue
        if not isinstance(doc, dict):
            continue
        try:
            if "payload" in doc and "signatures" in doc:
                check_signed(doc, signer)
                checked += 1
            elif "ciphertext" in doc:
                check_encrypted(doc, recipient)
                checked += 1
        except Exception as e:  # noqa: BLE001 - every JOSE failure is reported by name
            failed.append(f"{vector['id']}: {type(e).__name__}: {e}")
    for line in failed:
        print(f"conformance-jose: {line}", file=sys.stderr)
    print(f"conformance-jose: {checked - len(failed)} of {checked} JOSE checks passed")
    return 1 if failed or not checked else 0


def main(argv: list[str]) -> int:
    if not argv or argv[0] != "run" or len(argv) > 2:
        print(__doc__, file=sys.stderr)
        return 2
    return run(Path(argv[1]) if len(argv) == 2 else ROOT / "conformance/core-04")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
