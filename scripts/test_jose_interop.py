# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/jose_interop.py's rules, without jwcrypto.

The check itself needs the packages of scripts/jose-requirements.txt and a
build of the vcon crate's example; CI's jose-interop job runs it. These
tests hold the parts that need neither: how a payload is unpacked, how a
value is changed, how one recipient is taken out of a JWE, the usage, and
how the job installs the pinned packages.

Run with: python3 -I scripts/test_jose_interop.py
"""

import base64
import gzip
import importlib.util
import io
import pathlib
import sys
import unittest
from contextlib import redirect_stderr

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
_spec = importlib.util.spec_from_file_location("jose_interop", HERE / "jose_interop.py")
ji = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ji)


class Unpacked(unittest.TestCase):
    def test_a_plain_payload_is_the_vcon(self):
        self.assertEqual(ji.unpacked("application/vcon", b"{}"), b"{}", "as it is")

    def test_a_gzip_payload_is_inflated(self):
        self.assertEqual(
            ji.unpacked("application/vcon+gzip", gzip.compress(b"{}")), b"{}", "inflated"
        )

    def test_any_other_cty_fails(self):
        for cty in (None, "application/json", "application/vcon+GZIP"):
            with self.assertRaises(ji.Failed, msg=repr(cty)):
                ji.unpacked(cty, b"{}")


class Tampered(unittest.TestCase):
    def test_the_first_byte_changes_and_nothing_else(self):
        for raw in (b"\x00\x01\x02", b"\xff" * 32, b"signature"):
            text = base64.urlsafe_b64encode(raw).decode().rstrip("=")
            changed = ji.b64url_decode(ji.tampered(text))
            self.assertNotEqual(changed[0], raw[0], f"{raw!r}: the first byte differs")
            self.assertEqual(changed[1:], raw[1:], f"{raw!r}: the rest is the same")

    def test_an_empty_value_cannot_be_changed(self):
        with self.assertRaises(ValueError, msg="nothing to change"):
            ji.tampered("")


class Flattened(unittest.TestCase):
    def test_one_recipient_with_the_shared_members(self):
        jwe = {
            "unprotected": {"enc": "A256CBC-HS512"},
            "recipients": [
                {"header": {"alg": "RSA-OAEP"}, "encrypted_key": "a"},
                {"header": {"alg": "RSA-OAEP"}, "encrypted_key": "b"},
            ],
            "iv": "i",
            "ciphertext": "c",
            "tag": "t",
        }
        self.assertEqual(
            ji.flattened(jwe, 1),
            {
                "unprotected": {"enc": "A256CBC-HS512"},
                "header": {"alg": "RSA-OAEP"},
                "encrypted_key": "b",
                "iv": "i",
                "ciphertext": "c",
                "tag": "t",
            },
            "RFC 7516 7.2.2's members, for the second recipient",
        )


class Headers(unittest.TestCase):
    def test_alg_protected_and_no_name_in_both_passes(self):
        self.assertIsNone(
            ji.check_headers("s", {"alg": "RS256", "cty": "application/vcon"}, {"x5c": ["MA=="]}),
            "the layout core-05 6.2.2 recommends",
        )

    def test_alg_only_in_the_unprotected_header_fails(self):
        with self.assertRaises(ji.Failed, msg="alg is not covered by the signature"):
            ji.check_headers("s", {"cty": "application/vcon"}, {"alg": "RS256"})

    def test_another_alg_fails(self):
        for alg in ("none", "HS256", None):
            with self.assertRaises(ji.Failed, msg=repr(alg)):
                ji.check_headers("s", {"alg": alg}, {})

    def test_a_name_in_both_headers_fails_and_is_named(self):
        with self.assertRaises(ji.Failed, msg="alg repeats") as caught:
            ji.check_headers("s", {"alg": "RS256", "uuid": "u"}, {"alg": "RS256", "uuid": "u"})
        self.assertIn("alg, uuid", str(caught.exception), "both names are reported")


class Usage(unittest.TestCase):
    def test_anything_but_run_and_one_path_is_refused(self):
        for argv in ([], ["run"], ["check", "x"], ["run", "x", "y"]):
            err = io.StringIO()
            with redirect_stderr(err):
                self.assertEqual(ji.main(argv), 2, f"{argv}: exit 2")
            self.assertIn("usage:", err.getvalue(), f"{argv}: the usage")


class Pinned(unittest.TestCase):
    def requirements(self):
        return (HERE / "jose-requirements.txt").read_text()

    def test_jwcrypto_is_pinned_exactly(self):
        self.assertRegex(self.requirements(), r"(?m)^jwcrypto==\d+\.\d+\.\d+ \\$", "one exact version")

    def test_every_package_is_pinned_with_a_hash(self):
        text = self.requirements()
        heads = [b for b in text.split("\n") if b and not b.startswith(" ") and not b.startswith("#")]
        self.assertTrue(heads, "packages are listed")
        for line in heads:
            self.assertIn("==", line, f"{line} is exact")
        for entry in text.split("==")[1:]:
            self.assertIn("--hash=sha256:", entry, "each package has its hashes")

    def test_the_job_installs_with_hashes_and_runs_the_check(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        job = ci.split("\n  jose-interop:", 1)[1].split("\n  ci-success:", 1)[0]
        self.assertIn("-r scripts/jose-requirements.txt", job, "the job uses the file")
        for flag in ("--require-hashes", "--no-deps", "--only-binary :all:"):
            self.assertIn(flag, job, flag)
        self.assertIn("--features aws-lc --example jose_interop", job, "it builds the example")
        self.assertIn("scripts/jose_interop.py run target/debug/examples/jose_interop", job, "and checks it")


if __name__ == "__main__":
    unittest.main()
