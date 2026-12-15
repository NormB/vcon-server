# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/check_security_txt.py: the site's RFC 9116 security.txt is
valid, names the project's report route, its own URL and policy, and is
renewed before its Expires.

The tracked file is checked against today's clock, so a commit made within
30 days of its Expires fails here: the file is renewed before it goes stale.
The rules are tested as functions over a file's bytes and a given clock.

Run with: python3 -I scripts/test_check_security_txt.py
"""

import contextlib
import datetime as dt
import importlib.util
import io
import pathlib
import sys
import tempfile
import tomllib
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
spec = importlib.util.spec_from_file_location("check_security_txt", HERE / "check_security_txt.py")
sectxt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sectxt)

TRACKED = ROOT / "website/static/.well-known/security.txt"
NOW = dt.datetime(2026, 12, 13, 12, 0, 0, tzinfo=dt.timezone.utc)
GOOD_EXPIRES = "2027-06-01T00:00:00Z"
REPO = "https://github.com/NormB/vcon-server"
BASE = "https://vcon-server.com"
SECURITY_MD = 'open the Security tab and choose "Report a vulnerability".'


def doc(*lines, eol="\n"):
    """A security.txt body: each line followed by `eol`."""
    return "".join(line + eol for line in lines).encode("utf-8")


def fields(**over):
    """A body that passes every rule, with fields replaced or (None) left out."""
    values = {
        "Contact": f"{REPO}/security/advisories/new",
        "Expires": GOOD_EXPIRES,
        "Policy": f"{REPO}/blob/main/SECURITY.md",
        "Preferred-Languages": "en",
        "Canonical": f"{BASE}/.well-known/security.txt",
    }
    values.update({k.replace("_", "-"): v for k, v in over.items()})
    return doc(*(f"{k}: {v}" for k, v in values.items() if v is not None))


def all_problems(data, now=NOW):
    return sectxt.problems(data, now) + sectxt.project_problems(data, SECURITY_MD, BASE, REPO)


class TheTrackedFile(unittest.TestCase):
    def test_the_tracked_file_passes_today(self):
        now = dt.datetime.now(dt.timezone.utc)
        bad = sectxt.problems(TRACKED.read_bytes(), now)
        self.assertEqual(bad, [], f"{TRACKED} fails RFC 9116 or is within 30 days of Expires; renew it")

    def test_the_tracked_file_names_this_site_and_its_report_route(self):
        config = tomllib.loads((ROOT / "website/config.toml").read_text(encoding="utf-8"))
        bad = sectxt.project_problems(
            TRACKED.read_bytes(),
            (ROOT / "SECURITY.md").read_text(encoding="utf-8"),
            config["base_url"],
            config["extra"]["repo"],
        )
        self.assertEqual(bad, [], "Canonical, Contact and Policy follow website/config.toml and SECURITY.md")

    def test_the_command_passes_the_tracked_file(self):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            rc = sectxt.main(["--file", str(TRACKED)])
        self.assertEqual(rc, 0, f"the tracked file passes: {out.getvalue()}")


class Rfc9116(unittest.TestCase):
    def test_a_complete_file_passes(self):
        self.assertEqual(all_problems(fields()), [], "every field right")

    def test_crlf_comments_and_blank_lines_are_allowed(self):
        body = doc("# Report here.", "", *fields().decode().splitlines(), "", eol="\r\n")
        self.assertEqual(all_problems(body), [], "CRLF, a comment and blank lines")

    def test_each_broken_rule_is_named(self):
        cases = {
            "no Contact field": fields(Contact=None),
            "no Expires field": fields(Expires=None),
            "is not a URI": fields(Contact="security@example.com"),
            "does not begin with https": fields(Policy="http://example.com/policy"),
            "not an RFC 3339 date-time": fields(Expires="2027-06-01"),
            "not a comma-separated list": fields(Preferred_Languages="en,,de"),
            "is not a field": fields() + b"no colon here\n",
            "no line end": fields().rstrip(b"\n"),
        }
        for want, body in cases.items():
            self.assertTrue(
                any(want in p for p in all_problems(body)), f"{want!r} is reported: {all_problems(body)}"
            )

    def test_two_expires_are_refused(self):
        body = fields() + f"Expires: {GOOD_EXPIRES}\n".encode()
        self.assertIn("Expires appears 2 times; RFC 9116 section 2.5.5 allows one", all_problems(body), "one Expires only")

    def test_a_file_that_is_not_utf8_is_refused(self):
        self.assertTrue(
            any("not UTF-8" in p for p in sectxt.problems(b"Contact: \xff\n", NOW)), "bytes that are not UTF-8"
        )

    def test_a_clock_without_a_time_zone_is_a_usage_error(self):
        with self.assertRaises(ValueError, msg="a naive clock cannot be compared with Expires"):
            sectxt.problems(fields(), NOW.replace(tzinfo=None))


class Expires(unittest.TestCase):
    def at(self, expires):
        return sectxt.problems(fields(Expires=expires), NOW)

    def test_a_past_expires_is_refused(self):
        self.assertTrue(any("has passed" in p for p in self.at("2026-12-13T11:59:59Z")), "expired a second ago")

    def test_thirty_days_or_fewer_left_is_refused(self):
        self.assertTrue(any("within 30" in p for p in self.at("2027-01-12T12:00:00Z")), "exactly 30 days left")
        self.assertEqual(self.at("2027-01-12T12:00:01Z"), [], "a second over 30 days passes")

    def test_more_than_366_days_away_is_refused(self):
        self.assertTrue(any("more than 366" in p for p in self.at("2027-12-15T12:00:00Z")), "367 days away")
        self.assertEqual(self.at("2027-12-14T12:00:00Z"), [], "366 days away passes")

    def test_an_offset_is_honoured(self):
        # 11:59:59-00:01 is 12:00:59Z, a minute after NOW: not passed, but
        # within 30 days.
        bad = self.at("2026-12-13T11:59:59-00:01")
        self.assertFalse(any("has passed" in p for p in bad), f"the offset moves it past NOW: {bad}")


class TheProject(unittest.TestCase):
    def test_canonical_must_be_the_sites_url_of_the_file(self):
        bad = all_problems(fields(Canonical="https://example.com/.well-known/security.txt"))
        self.assertIn(f"no Canonical {BASE}/.well-known/security.txt, the site's URL of the file", bad, "another site")

    def test_the_first_contact_must_be_the_private_report_form(self):
        bad = all_problems(fields(Contact=f"{REPO}/issues/new"))
        self.assertTrue(any("first Contact must be" in p for p in bad), f"public issues are not the route: {bad}")

    def test_a_security_policy_without_the_route_is_refused(self):
        bad = sectxt.project_problems(fields(), "Email us.", BASE, REPO)
        self.assertTrue(any("SECURITY.md no longer" in p for p in bad), f"the form is SECURITY.md's: {bad}")

    def test_policy_and_language_are_required(self):
        bad = all_problems(fields(Policy=None, Preferred_Languages=None))
        self.assertIn(f"no Policy {REPO}/blob/main/SECURITY.md", bad, "the policy link")
        self.assertIn("no Preferred-Languages field", bad, "the language")


class TheBuiltSite(unittest.TestCase):
    def site(self, files):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = pathlib.Path(tmp.name)
        for name, body in files.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_bytes(body)
        return root

    def run_site(self, root):
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as err:
            rc = sectxt.main(["--site", str(root)], now=NOW)
        return rc, err.getvalue()

    def test_only_well_known_may_be_hidden(self):
        root = self.site({".well-known/security.txt": b"x", ".git/HEAD": b"x", "a/.env": b"x", "index.html": b"x"})
        self.assertEqual(sectxt.hidden_paths(root), [".git", "a/.env"], "each hidden path but .well-known, once")

    def test_a_site_with_the_file_passes(self):
        rc, err = self.run_site(self.site({".well-known/security.txt": fields(), "index.html": b"x"}))
        self.assertEqual(rc, 0, f"a built site that serves a valid file: {err}")

    def test_a_site_without_the_file_fails(self):
        rc, err = self.run_site(self.site({"index.html": b"x"}))
        self.assertEqual(rc, 1, "the site would answer 404")
        self.assertIn("cannot read", err, "the missing file is named")

    def test_a_site_with_another_hidden_path_fails(self):
        rc, err = self.run_site(self.site({".well-known/security.txt": fields(), ".nojekyll": b""}))
        self.assertEqual(rc, 1, "the upload would publish .nojekyll")
        self.assertIn("hidden path .nojekyll", err, "the path is named")


if __name__ == "__main__":
    unittest.main()
