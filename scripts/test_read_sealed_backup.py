# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/read_sealed_backup.py without the `cryptography` package.

CI's jose-interop job runs the reader on the sample backup with that
package. These tests hold the parts that need none: ML-KEM's decryption,
against the value the sample's vectors state, the rules for names, the JSON
rules, and the refusals before any key is used.

Run with: python3 -I scripts/test_read_sealed_backup.py
"""

import base64
import contextlib
import hashlib
import importlib.util
import io
import json
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
SAMPLE = HERE.parent / "crates/vcon-server/tests/data/sealed-backup"
_spec = importlib.util.spec_from_file_location("reader", HERE / "read_sealed_backup.py")
reader = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(reader)


class MlKem(unittest.TestCase):
    def setUp(self):
        file = json.loads((SAMPLE / "custodian.key").read_text())
        self.private = base64.b64decode(file["key"])[:3168]
        backup = (SAMPLE / "backup.sealed").read_bytes()
        self.sent = backup[101 + 48 :][:1568]
        self.k1 = bytes.fromhex(json.loads((SAMPLE / "vectors.json").read_text())["k1"])

    def test_it_finds_the_secret_the_server_made(self):
        self.assertEqual(reader.ml_kem_1024(self.private, self.sent), self.k1)

    def test_another_key_or_ciphertext_gives_another_secret(self):
        """One changed bit may not: the reader's comment says why that is
        found elsewhere."""
        half = len(self.sent) // 2
        changed = bytes(half) + self.sent[half:]
        self.assertNotEqual(reader.ml_kem_1024(self.private, changed), self.k1)
        other = bytes(768) + self.private[768:]
        self.assertNotEqual(reader.ml_kem_1024(other, self.sent), self.k1)


class Names(unittest.TestCase):
    def refused(self, *names):
        """Whether one of the names is refused: `-` before one taken back,
        `=` before a tenant's directory that is."""
        held = reader.Names()
        try:
            for name in names:
                if name[0] == "-":
                    held.dropped_file(name[1:])
                elif name[0] == "=":
                    held.dropped_tenant(name[1:])
                else:
                    held.file(name)
        except reader.Refused:
            return True
        return False

    def test_a_data_directory_is_taken(self):
        names = ("tenants/a/o/1", "tenants/a/o/2", "-tenants/a/o/1", "tenants/a/c")
        self.assertFalse(self.refused(*names, "tenants/b/c", "=tenants/a", "registry.key", "s"))

    def test_the_pages_rules_are_kept(self):
        for names in (
            ("a", "a"),
            ("b", "a"),
            ("a", "a-b", "a/b"),
            ("tenants/a",),
            ("tenants",),
            ("-a",),
            ("a", "-a"),
            ("tenants/a/x", "tenants/a/x"),
            ("tenants/a/x", "tenants/a/x/y"),
            ("tenants/a/x", "tenants/b/x", "tenants/a/y"),
            ("tenants/a/x", "b", "tenants/a/y"),
            ("tenants/a/x", "=tenants/a", "tenants/a/y"),
            ("tenants/a/x", "=tenants/a", "=tenants/a"),
            ("tenants/a/x", "tenants/b/x", "-tenants/a/x"),
        ):
            with self.subTest(names=names):
                self.assertTrue(self.refused(*names))


class Json(unittest.TestCase):
    def test_a_member_more_less_or_twice_is_refused(self):
        self.assertEqual(reader.parsed(b'{"format":"f","a":1}', "f", {"a"})["a"], 1)
        for text in (
            b'{"format":"f"}',
            b'{"format":"f","a":1,"b":2}',
            b'{"format":"f","a":1,"a":1}',
            b'{"format":"g","a":1}',
            b"[]",
            b"\xff",
        ):
            with self.subTest(text=text), self.assertRaises(reader.Refused):
                reader.parsed(text, "f", {"a"})

    def test_an_integer_is_one_every_reader_holds(self):
        self.assertTrue(reader.is_count(2**53 - 1))
        for value in (2**53, -1, 1.0, True, "1", None):
            with self.subTest(value=value):
                self.assertFalse(reader.is_count(value))


class Command(unittest.TestCase):
    def run_on(self, backup):
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "backup"
            path.write_bytes(backup)
            args = [str(path), "--key", str(SAMPLE / "custodian.key")]
            args += ["--signer", str(SAMPLE / "server.key.pub")]
            err = io.StringIO()
            with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
                return reader.main(args), err.getvalue()

    def test_what_is_no_backup_is_refused_before_a_key_is_used(self):
        whole = (SAMPLE / "backup.sealed").read_bytes()
        for backup, why in (
            (b"", "cut short in its header"),
            (b"x" * 200, "not a sealed backup"),
            (whole[:3000], "cut short in its header"),
            (whole[:9] + b"\x02" + whole[10:], "another version or suite"),
            (whole[:60] + b"\0\0\0\0" + whole[64:], "signed by another key"),
        ):
            with self.subTest(why=why):
                code, said = self.run_on(backup)
                self.assertEqual(code, 1)
                self.assertIn(why, said)

    def test_the_samples_digest_is_the_one_that_was_released(self):
        """The sample is made once: a later build must open these bytes."""
        whole = (SAMPLE / "backup.sealed").read_bytes()
        self.assertEqual(hashlib.sha256(whole).hexdigest(), SAMPLE_SHA256)


SAMPLE_SHA256 = "64f8cbd76cd5621f4f6410cb67bca7060c408f75013fc588e6c0ac0848538a42"


if __name__ == "__main__":
    unittest.main()
