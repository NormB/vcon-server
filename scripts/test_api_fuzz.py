# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/api_fuzz.py and scripts/api_fuzz_hooks.py: the API schema
fuzz of CI's "api-fuzz" job.

The job runs schemathesis (pinned in scripts/schemathesis-requirements.txt)
against a live server from the OpenAPI document that server serves, once
per key: a tenant key with every tenant scope, a read-only key of the same
tenant, the operator key, an operator key of the inventory scope and no key. Besides schemathesis's own checks,
each pass holds rules of this server: no answer carries the other
tenant's vCon, a masked view never carries content, a read-only key
changes nothing, and no operation that needs a key answers without one.
These tests drive each rule with values given here, the hooks module
through a stand-in for schemathesis's `check` decorator, and the command
line of each pass. No server and no schemathesis run here; CI's job runs
both on each push to main. ServerLog drives `run` itself against small
stand-ins for both, to show the server's log is kept on every outcome.

Run with: python3 -I scripts/test_api_fuzz.py
"""

import importlib.util
import json
import pathlib
import re
import sys
import types
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent


def load(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


af = load("api_fuzz")
DOC = json.loads((ROOT / "crates/vcon-server/openapi.json").read_text())
MARKERS = {
    "other_tenant": ["fuzz-b-7f3a", "0b9c6a3e-2f41-4d5e-9a1b-7c8d9e0f1a2b"],
    "content": ["fuzz-a-content-91c2"],
}


class Operations(unittest.TestCase):
    def test_lists_every_method_of_every_path(self):
        ops = af.operations(DOC)
        self.assertIn(("GET", "/vcons"), ops, "a list")
        self.assertIn(("PATCH", "/admin/tenants/{id}"), ops, "a patch")
        self.assertEqual(len(ops), len(set(ops)), "each once")

    def test_path_parameters_are_no_operation(self):
        ops = af.operations(DOC)
        self.assertFalse([op for op in ops if op[0] == "PARAMETERS"], "a path's parameters are not a method")

    def test_counts_the_documents_operations(self):
        expected = sum(
            1 for item in DOC["paths"].values() for key in item if key in af.METHODS
        )
        self.assertEqual(len(af.operations(DOC)), expected, "every one")

    def test_a_document_without_paths_is_refused(self):
        with self.assertRaises(af.FuzzError, msg="nothing to fuzz"):
            af.operations({"openapi": "3.1.1"})

    def test_an_extension_key_on_a_path_is_no_operation(self):
        doc = {"paths": {"/a": {"get": {}, "x-note": {}, "summary": "s"}}}
        self.assertEqual(af.operations(doc), [("GET", "/a")], "only methods")


class Public(unittest.TestCase):
    def test_the_console_assets_need_no_key(self):
        public = af.public_operations(DOC)
        self.assertIn(("GET", "/console/console.js"), public, "a console asset")
        self.assertIn(("POST", "/console/csp-report"), public, "the CSP report")

    def test_the_vcons_need_a_key(self):
        public = af.public_operations(DOC)
        self.assertNotIn(("GET", "/vcons"), public, "a tenant route")
        self.assertNotIn(("GET", "/admin/tenants"), public, "an admin route")

    def test_a_session_route_is_not_public(self):
        self.assertNotIn(("GET", "/session"), af.public_operations(DOC), "it needs a session")

    def test_an_operation_without_its_own_security_takes_the_documents(self):
        doc = {"security": [{"bearer": []}], "paths": {"/a": {"get": {}}, "/b": {"get": {"security": []}}}}
        self.assertEqual(af.public_operations(doc), {("GET", "/b")}, "only the one that says []")

    def test_a_document_with_no_security_at_all_is_all_public(self):
        doc = {"paths": {"/a": {"get": {}}}}
        self.assertEqual(af.public_operations(doc), {("GET", "/a")}, "nothing asks for a key")

    def test_an_empty_requirement_among_others_makes_it_public(self):
        doc = {"paths": {"/a": {"get": {"security": [{"bearer": []}, {}]}}}}
        self.assertEqual(af.public_operations(doc), {("GET", "/a")}, "{} is no requirement")


class ReadKey(unittest.TestCase):
    def test_may_read_and_list(self):
        for op in (("GET", "/vcons"), ("GET", "/vcons/{uuid}"), ("GET", "/key")):
            self.assertIsNone(af.scope_violation("read", *op, 200, DOC), f"{op} is a read")

    def test_may_not_store(self):
        why = af.scope_violation("read", "POST", "/vcons", 201, DOC)
        self.assertIsNotNone(why, "a store with a read key")
        self.assertIn("POST /vcons", why, "named")

    def test_may_not_replace_or_delete(self):
        for op in (("PUT", "/vcons/{uuid}"), ("DELETE", "/vcons/{uuid}")):
            self.assertIsNotNone(af.scope_violation("read", *op, 200, DOC), f"{op} changes a vCon")

    def test_may_not_reach_legal_audit_or_admin(self):
        for op in (("GET", "/legal/vcons/{uuid}"), ("GET", "/audit"), ("GET", "/admin/tenants"),
                   ("PUT", "/tenant/settings"), ("POST", "/tenant/keys")):
            self.assertIsNotNone(af.scope_violation("read", *op, 200, DOC), f"{op} needs another scope")

    def test_a_refusal_of_a_write_is_no_violation(self):
        for status in (400, 401, 403, 404, 409, 413, 415, 422):
            self.assertIsNone(af.scope_violation("read", "POST", "/vcons", status, DOC), f"{status} refuses")

    def test_a_public_operation_may_answer_any_key(self):
        self.assertIsNone(af.scope_violation("read", "POST", "/console/csp-report", 204, DOC), "public")

    def test_other_passes_hold_no_scope_rule(self):
        self.assertIsNone(af.scope_violation("full", "POST", "/vcons", 201, DOC), "every scope")
        self.assertIsNone(af.scope_violation("operator", "GET", "/admin/tenants", 200, DOC), "the operator")

    def test_every_read_key_operation_is_one_of_the_document(self):
        self.assertTrue(af.READ_KEY_MAY <= set(af.operations(DOC)), "no stale entry")


class NoKey(unittest.TestCase):
    def test_a_keyed_operation_answered_without_a_key_is_a_violation(self):
        why = af.auth_violation("none", "GET", "/vcons", 200, DOC)
        self.assertIsNotNone(why, "an answer without a key")
        self.assertIn("GET /vcons", why, "named")

    def test_401_is_the_refusal(self):
        self.assertIsNone(af.auth_violation("none", "GET", "/vcons", 401, DOC), "refused")

    def test_any_other_refusal_is_a_violation_too(self):
        why = af.auth_violation("none", "DELETE", "/vcons/{uuid}", 404, DOC)
        self.assertIsNotNone(why, "the key is checked before anything else is said")

    def test_a_public_operation_answers_without_a_key(self):
        self.assertIsNone(af.auth_violation("none", "GET", "/console/console.js", 200, DOC), "public")

    def test_a_method_the_document_does_not_name_is_no_operation(self):
        # schemathesis's unsupported_method check sends TRACE and the like;
        # the router answers 405 before any key is read, which that check
        # holds.
        self.assertIsNone(af.auth_violation("none", "TRACE", "/admin/audit", 405, DOC), "not an operation")

    def test_keyed_passes_hold_no_auth_rule(self):
        self.assertIsNone(af.auth_violation("full", "GET", "/vcons", 404, DOC), "a key was sent")


class Leaks(unittest.TestCase):
    def test_the_other_tenants_marker_is_a_leak(self):
        why = af.leak_violation(b'{"subject": "fuzz-b-7f3a"}', "", MARKERS)
        self.assertIsNotNone(why, "the other tenant's content")
        self.assertIn("fuzz-b-7f3a", why, "the marker named")

    def test_the_other_tenants_uuid_is_a_leak(self):
        why = af.leak_violation(b"0b9c6a3e-2f41-4d5e-9a1b-7c8d9e0f1a2b", "", MARKERS)
        self.assertIsNotNone(why, "even its id")

    def test_a_body_without_a_marker_is_clean(self):
        self.assertIsNone(af.leak_violation(b'{"items": []}', "", MARKERS), "nothing of tenant B")

    def test_an_empty_body_is_clean(self):
        self.assertIsNone(af.leak_violation(b"", "", MARKERS), "no body")

    def test_content_in_a_masked_view_is_a_leak(self):
        why = af.leak_violation(b'{"dialog": [{"body": "fuzz-a-content-91c2"}]}', "view=masked", MARKERS)
        self.assertIsNotNone(why, "the masked view shows no content")
        self.assertIn("masked", why, "said to be the masked view")

    def test_content_in_a_plain_read_is_no_leak(self):
        body = b'{"dialog": [{"body": "fuzz-a-content-91c2"}]}'
        self.assertIsNone(af.leak_violation(body, "", MARKERS), "the tenant's own read")

    def test_the_masked_view_is_found_among_other_parameters(self):
        body = b"fuzz-a-content-91c2"
        self.assertIsNotNone(af.leak_violation(body, "a=1&view=masked", MARKERS), "second parameter")

    def test_a_view_that_is_not_masked_holds_no_content_rule(self):
        self.assertIsNone(af.leak_violation(b"fuzz-a-content-91c2", "view=full", MARKERS), "not masked")

    def test_a_masked_view_given_as_a_mapping_is_read(self):
        self.assertIsNotNone(af.leak_violation(b"fuzz-a-content-91c2", {"view": "masked"}, MARKERS), "dict")

    def test_a_gzip_body_is_read_unpacked(self):
        import gzip

        why = af.leak_violation(gzip.compress(b"fuzz-b-7f3a"), "", MARKERS)
        self.assertIsNotNone(why, "an application/vcon+gzip answer hides nothing")

    def test_a_marker_in_another_case_is_still_a_leak(self):
        self.assertIsNotNone(af.leak_violation(b"FUZZ-B-7F3A", "", MARKERS), "case")


class Markers(unittest.TestCase):
    def test_each_run_has_markers_of_its_own(self):
        a, b = af.new_markers(), af.new_markers()
        self.assertNotEqual(a["content"], b["content"], "the content marker is random")
        self.assertNotEqual(a["other_tenant"], b["other_tenant"], "and the other tenant's")

    def test_the_other_tenants_markers_hold_its_vcons_uuid(self):
        import re

        held = af.new_markers()["other_tenant"]
        uuids = [m for m in held if re.fullmatch(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}", m)]
        self.assertEqual(len(uuids), 1, f"one version 4 uuid among {held}")

    def test_a_marker_is_long_enough_never_to_be_generated(self):
        m = af.new_markers()
        for value in m["other_tenant"] + m["content"]:
            self.assertGreaterEqual(len(value), 20, f"{value} is unguessable")

    def test_the_seed_vcon_carries_its_marker_in_the_content(self):
        body = json.loads(af.seed_vcon("0b9c6a3e-2f41-4d5e-9a1b-7c8d9e0f1a2b", "fuzz-x-1"))
        self.assertEqual(body["uuid"], "0b9c6a3e-2f41-4d5e-9a1b-7c8d9e0f1a2b", "its uuid")
        self.assertIn("fuzz-x-1", body["dialog"][0]["body"], "in the dialog")
        self.assertIn("fuzz-x-1", body["subject"], "in the subject")

    def test_the_seed_vcons_parties_are_reserved_values(self):
        body = json.loads(af.seed_vcon("0b9c6a3e-2f41-4d5e-9a1b-7c8d9e0f1a2b", "m"))
        for party in body["parties"]:
            self.assertTrue(party["mailto"].endswith("@example.com"), "example.com")
            self.assertTrue(party["tel"].startswith("+1-555-01"), "555-01xx")

    def test_the_markers_file_round_trips(self):
        m = af.new_markers()
        self.assertEqual(json.loads(json.dumps(m)), m, "JSON")


class Passes(unittest.TestCase):
    def keys(self):
        return {"full": "vcs_a", "read": "vcs_r", "operator": "vcs_o", "inventory": "vcs_i", "none": None}

    def test_five_passes_in_order(self):
        names = [p["name"] for p in af.passes(self.keys())]
        self.assertEqual(names, ["full", "read", "operator", "inventory", "none"], "every key, then none")

    def test_a_missing_key_is_refused(self):
        keys = self.keys()
        del keys["operator"]
        with self.assertRaises(af.FuzzError, msg="no operator pass"):
            af.passes(keys)

    def test_the_command_fixes_seed_examples_and_database(self):
        argv = af.st_command(af.passes(self.keys())[0], "https://localhost:1", "/w/openapi.json", "/w/ca.pem", "/r")
        joined = " ".join(argv)
        self.assertIn(f"--seed {af.SEED}", joined, "the seed")
        self.assertIn(f"--max-examples {af.MAX_EXAMPLES}", joined, "the bound")
        self.assertIn("--generation-database none", joined, "nothing carried between runs")
        # The settings file enables every check: a --checks on the command
        # line would come first and hide its per-operation statuses.
        self.assertNotIn("--checks", argv, "no checks on the command line")
        self.assertIn("--tls-verify /w/ca.pem", joined, "the run's CA")
        self.assertEqual(argv[3:5], ["run", "/w/openapi.json"], "the served document")

    def test_the_key_goes_in_a_header(self):
        argv = af.st_command(af.passes(self.keys())[1], "https://localhost:1", "/w/o.json", "/w/ca.pem", "/r")
        self.assertIn("Authorization: Bearer vcs_r", argv, "one argument")

    def test_no_key_sends_no_header(self):
        argv = af.st_command(af.passes(self.keys())[4], "https://localhost:1", "/w/o.json", "/w/ca.pem", "/r")
        self.assertNotIn("-H", argv, "no header at all")

    def test_each_pass_writes_its_own_reports(self):
        dirs = {
            af.st_command(p, "https://h:1", "/o.json", "/ca", "/r")[-1] for p in af.passes(self.keys())
        }
        self.assertEqual(len(dirs), 5, "one directory each")

    def test_the_command_never_prints_the_key(self):
        argv = af.st_command(af.passes(self.keys())[0], "https://h:1", "/o.json", "/ca", "/r")
        self.assertIn("--output-sanitize", argv, "sanitized")
        self.assertEqual(argv[argv.index("--output-sanitize") + 1], "true", "on")

    def test_a_url_that_is_not_https_is_refused(self):
        with self.assertRaises(af.FuzzError, msg="the server listens on TLS only"):
            af.st_command(af.passes(self.keys())[0], "http://h:1", "/o.json", "/ca", "/r")

    def test_the_hooks_module_is_named_in_the_environment(self):
        env = af.st_env(af.passes(self.keys())[1], "/w/markers.json", {"PATH": "/bin"})
        self.assertEqual(env["SCHEMATHESIS_HOOKS"], "api_fuzz_hooks", "the hooks")
        self.assertEqual(env["API_FUZZ_PASS"], "read", "the pass")
        self.assertEqual(env["API_FUZZ_MARKERS"], "/w/markers.json", "the markers")
        self.assertIn(str(HERE), env["PYTHONPATH"], "importable")
        self.assertEqual(env["PATH"], "/bin", "the rest kept")


class SessionRoutes(unittest.TestCase):
    """A key and a session cookie in one request are refused
    (key-and-session), so a pass that sends a key leaves out the routes
    that take a session alone; the pass without a key runs them."""

    def keys(self):
        return {"full": "vcs_a", "read": "vcs_r", "operator": "vcs_o", "inventory": "vcs_i", "none": None}

    def test_the_session_routes_are_the_ones_that_take_a_session_alone(self):
        self.assertEqual(af.session_only_paths(DOC), ["/session", "/session/logout"], "from the document")

    def test_a_path_with_one_keyed_method_is_not_session_only(self):
        doc = {"paths": {"/s": {"get": {"security": [{"session": []}]}, "post": {"security": [{"bearer": []}]}}}}
        self.assertEqual(af.session_only_paths(doc), [], "the keyed method is fuzzed with the key")

    def test_a_keyed_pass_leaves_them_out(self):
        argv = af.st_command(af.passes(self.keys())[0], "https://h:1", "/o.json", "/ca", "/r", DOC)
        pairs = [argv[i + 1] for i, a in enumerate(argv) if a == "--exclude-path"]
        self.assertEqual(pairs, ["/session", "/session/logout"], "both left out")

    def test_the_pass_without_a_key_runs_them(self):
        argv = af.st_command(af.passes(self.keys())[4], "https://h:1", "/o.json", "/ca", "/r", DOC)
        self.assertNotIn("--exclude-path", argv, "every operation")


class Generated(unittest.TestCase):
    """Requests the document allows and the server refuses by a rule the
    document cannot state; the hooks do not send them."""

    def test_view_with_another_parameter_is_not_sent(self):
        self.assertFalse(af.query_allowed({"view": "masked", "reveal": "parties"}), "view is the only parameter")

    def test_view_alone_is_sent(self):
        self.assertTrue(af.query_allowed({"view": "masked"}), "alone")

    def test_a_query_without_view_is_sent(self):
        self.assertTrue(af.query_allowed({"reveal": "parties", "limit": 3}), "no view")

    def test_no_query_is_sent(self):
        self.assertTrue(af.query_allowed(None), "none at all")

    def test_an_idle_limit_above_the_absolute_one_is_not_sent(self):
        body = {"session.idle_seconds": 900, "session.absolute_seconds": 300}
        self.assertFalse(af.body_allowed("PUT", "/tenant/settings", body), "idle above absolute")

    def test_an_idle_limit_at_the_absolute_one_is_sent(self):
        body = {"session.idle_seconds": 600, "session.absolute_seconds": 600}
        self.assertTrue(af.body_allowed("PUT", "/tenant/settings", body), "equal is allowed")

    def test_one_limit_alone_is_sent(self):
        self.assertTrue(
            af.body_allowed("PUT", "/tenant/settings", {"session.idle_seconds": 900}), "the other is stored"
        )

    def test_a_null_limit_is_sent(self):
        body = {"session.idle_seconds": 900, "session.absolute_seconds": None}
        self.assertTrue(af.body_allowed("PUT", "/tenant/settings", body), "null is the default")

    def test_the_rule_holds_only_the_settings_route(self):
        body = {"session.idle_seconds": 900, "session.absolute_seconds": 300}
        self.assertTrue(af.body_allowed("PUT", "/tenant/other", body), "another route")

    def test_an_mcp_request_names_both_media_types_it_must_accept(self):
        got = af.headers_for("POST", "/mcp", {"X-A": "1"})
        self.assertEqual(got["Accept"], "application/json, text/event-stream", "the transport's rule")
        self.assertEqual(got["X-A"], "1", "the others kept")

    def test_an_mcp_request_with_its_own_accept_keeps_it(self):
        got = af.headers_for("POST", "/mcp", {"accept": "text/plain"})
        self.assertEqual(got, {"accept": "text/plain"}, "what the case says, so 406 is still fuzzed")

    def test_other_routes_get_no_accept(self):
        self.assertEqual(af.headers_for("POST", "/vcons", None), None, "unchanged")

    def test_a_body_that_is_no_object_is_sent(self):
        self.assertTrue(af.body_allowed("PUT", "/tenant/settings", "x"), "the server refuses it as invalid")


class FakeResponse:
    def __init__(self, status, content=b"", headers=None):
        self.status_code = status
        self.content = content
        self.headers = headers or {}


class FakeCase:
    def __init__(self, method, path, query=None):
        self.method = method
        self.path = path
        self.query = query


class Hooks(unittest.TestCase):
    """api_fuzz_hooks.py, imported with a stand-in for schemathesis."""

    def load_hooks(self, pass_name, tmp):
        registered = {}
        fake = types.ModuleType("schemathesis")

        def check(func):
            registered[func.__name__] = func
            return func

        fake.check = check
        self.hooks = {}

        def hook(func):
            self.hooks[func.__name__] = func
            return func

        fake.hook = hook
        markers = pathlib.Path(tmp, "markers.json")
        markers.write_text(json.dumps(MARKERS))
        pathlib.Path(tmp, "openapi.json").write_text(json.dumps(DOC))
        saved = sys.modules.get("schemathesis")
        sys.modules["schemathesis"] = fake
        self.addCleanup(lambda: sys.modules.pop("schemathesis", None) if saved is None else None)
        import os

        old = dict(os.environ)
        os.environ.update(API_FUZZ_PASS=pass_name, API_FUZZ_MARKERS=str(markers))
        self.addCleanup(lambda: (os.environ.clear(), os.environ.update(old)))
        sys.modules.pop("api_fuzz_hooks", None)
        load("api_fuzz_hooks")
        return registered

    def tmp(self):
        import tempfile

        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        return d.name

    def test_registers_the_three_checks(self):
        got = self.load_hooks("full", self.tmp())
        self.assertEqual(
            sorted(got), ["auth_held", "scope_held", "store_answer_conforms", "tenant_bounds_held"], "each rule"
        )

    def test_a_store_without_warnings_skips_the_built_in_checks(self):
        # The fake schemathesis has no specs module: reaching the built-in
        # checks would raise ImportError.
        got = self.load_hooks("full", self.tmp())
        self.assertIsNone(got["store_answer_conforms"](None, FakeResponse(201), FakeCase("POST", "/vcons")), "skipped")
        self.assertIsNone(got["store_answer_conforms"](None, FakeResponse(200, b"[]"), FakeCase("GET", "/vcons")),
                          "another operation is not this check's")

    def test_a_store_with_a_body_runs_the_built_in_checks(self):
        got = self.load_hooks("full", self.tmp())
        ran = []
        checks = types.ModuleType("schemathesis.specs.openapi.checks")
        checks.content_type_conformance = lambda ctx, r, c: ran.append("content_type")
        checks.response_schema_conformance = lambda ctx, r, c: ran.append("schema")
        for name in ["schemathesis.specs", "schemathesis.specs.openapi"]:
            self.addCleanup(sys.modules.pop, name, None)
            sys.modules[name] = types.ModuleType(name)
        self.addCleanup(sys.modules.pop, checks.__name__, None)
        sys.modules[checks.__name__] = checks
        sys.modules["schemathesis.specs.openapi"].checks = checks
        sys.modules["schemathesis.specs"].openapi = sys.modules["schemathesis.specs.openapi"]
        sys.modules["schemathesis"].specs = sys.modules["schemathesis.specs"]
        body = FakeResponse(201, b'{"warnings":[]}', {"content-type": ["application/json"]})
        got["store_answer_conforms"](None, body, FakeCase("POST", "/vcons"))
        self.assertEqual(ran, ["content_type", "schema"], "a warnings body is held to the document")
        ran.clear()
        got["store_answer_conforms"](None, FakeResponse(201, b"", {"content-type": ["text/plain"]}),
                                     FakeCase("POST", "/vcons"))
        self.assertEqual(ran, ["content_type", "schema"], "a content type without a body is checked")

    def test_a_leak_fails_the_check_with_an_assertion(self):
        got = self.load_hooks("full", self.tmp())
        with self.assertRaises(AssertionError, msg="schemathesis reports an AssertionError as a failure"):
            got["tenant_bounds_held"](None, FakeResponse(200, b"fuzz-b-7f3a"), FakeCase("GET", "/vcons"))

    def test_a_clean_answer_passes(self):
        got = self.load_hooks("full", self.tmp())
        self.assertIsNone(
            got["tenant_bounds_held"](None, FakeResponse(200, b"{}"), FakeCase("GET", "/vcons")), "clean"
        )

    def test_the_read_pass_holds_the_scope(self):
        got = self.load_hooks("read", self.tmp())
        with self.assertRaises(AssertionError, msg="a store with a read key"):
            got["scope_held"](None, FakeResponse(201), FakeCase("POST", "/vcons"))

    def test_the_none_pass_holds_the_key(self):
        got = self.load_hooks("none", self.tmp())
        with self.assertRaises(AssertionError, msg="an answer without a key"):
            got["auth_held"](None, FakeResponse(200), FakeCase("GET", "/vcons"))

    def test_the_masked_view_is_read_from_the_case_query(self):
        got = self.load_hooks("full", self.tmp())
        with self.assertRaises(AssertionError, msg="content in the masked view"):
            got["tenant_bounds_held"](
                None, FakeResponse(200, b"fuzz-a-content-91c2"), FakeCase("GET", "/vcons/{uuid}", {"view": "masked"})
            )

    def test_registers_the_two_filters(self):
        self.load_hooks("full", self.tmp())
        self.assertEqual(sorted(self.hooks), ["filter_body", "filter_query", "map_headers"], "each hook")

    def test_the_header_map_reads_the_operation_from_the_context(self):
        self.load_hooks("full", self.tmp())
        ctx = types.SimpleNamespace(operation=types.SimpleNamespace(method="post", path="/mcp"))
        self.assertIn("text/event-stream", self.hooks["map_headers"](ctx, {})["Accept"], "added")

    def test_the_query_filter_drops_view_with_reveal(self):
        self.load_hooks("full", self.tmp())
        self.assertFalse(self.hooks["filter_query"](None, {"view": "masked", "reveal": "parties"}), "dropped")
        self.assertTrue(self.hooks["filter_query"](None, {"view": "masked"}), "kept")

    def test_the_body_filter_reads_the_operation_from_the_context(self):
        self.load_hooks("full", self.tmp())
        op = types.SimpleNamespace(method="put", path="/tenant/settings")
        ctx = types.SimpleNamespace(operation=op)
        body = {"session.idle_seconds": 900, "session.absolute_seconds": 300}
        self.assertFalse(self.hooks["filter_body"](ctx, body), "dropped")
        other = types.SimpleNamespace(operation=types.SimpleNamespace(method="put", path="/vcons/{uuid}"))
        self.assertTrue(self.hooks["filter_body"](other, body), "another route keeps it")

    def test_an_unknown_pass_is_refused_at_import(self):
        with self.assertRaises(af.FuzzError, msg="a pass no rule knows"):
            self.load_hooks("guest", self.tmp())


POSITIVE = ["2xx", "3xx", "401", "403", "404", "409", "429", "5xx"]
NEGATIVE = ["400", "401", "403", "404", "405", "406", "409", "415", "422", "428", "429", "5xx"]
# The only statuses scripts/schemathesis.toml may add, and to which
# operations: each is a rule openapi.json states in prose.
ADDED = {
    "412": "every operation",
    "400": {("GET", "/vcons/{uuid}"), ("GET", "/legal/vcons/{uuid}"),
            ("GET", "/legal/vcons/{uuid}/versions/{version}"),
            # The search's own rules (search.rs Query::from_json).
            ("POST", "/vcons/search"),
            # What can be looked for (person.rs).
            ("POST", "/legal/person-find")},
    "422": {("POST", "/vcons"), ("PUT", "/vcons/{uuid}"), ("PUT", "/tenant/settings"),
            ("POST", "/admin/tenants/{id}/keys"), ("POST", "/tenant/keys"),
            ("PUT", "/admin/tenants/{id}/limits")},
    "406": {("POST", "/mcp")},
    # A deleted or purged vCon is gone, for any valid uuid of the path.
    "410": {("GET", "/vcons/{uuid}/consent"), ("PUT", "/vcons/{uuid}/consent"),
            ("DELETE", "/vcons/{uuid}/consent"), ("POST", "/vcons/{uuid}/renew"),
            ("POST", "/vcons/{uuid}/erase-party")},
    # The 16 KiB limit of a CSP report body (csp_report.rs BODY_LIMIT).
    "413": {("POST", "/console/csp-report")},
    # A JSON-RPC message's own rules, which the MCP tests hold.
    "400*": {("POST", "/mcp")},
}
MISSING_HEADER = ["400", "401", "403", "406", "415", "422"]


class BodilessStoreAnswer(unittest.TestCase):
    """The store and replace answers without warnings, which have no body."""

    def test_an_empty_store_answer_is_bodiless(self):
        for method, path, status in [("POST", "/vcons", 201), ("post", "/vcons", 200), ("PUT", "/vcons/{uuid}", 200)]:
            self.assertTrue(af.bodiless_store_answer(method, path, status, b"", {}), f"{method} {path} {status}")

    def test_a_warnings_body_is_not(self):
        self.assertFalse(af.bodiless_store_answer("POST", "/vcons", 201, b'{"warnings":[]}', {}), "a body")

    def test_a_content_type_without_a_body_is_not(self):
        headers = {"content-type": ["application/json"]}
        self.assertFalse(af.bodiless_store_answer("POST", "/vcons", 201, b"", headers), "a content type")

    def test_other_answers_are_not(self):
        self.assertFalse(af.bodiless_store_answer("POST", "/vcons", 422, b"", {}), "another status")
        self.assertFalse(af.bodiless_store_answer("PUT", "/vcons/{uuid}", 201, b"", {}), "PUT never answers 201")
        self.assertFalse(af.bodiless_store_answer("GET", "/vcons", 200, b"", {}), "another operation")

    def test_each_bodiless_answer_documents_the_warnings_body(self):
        for method, path, status in af.BODILESS_ANSWERS:
            got = DOC["paths"][path][method.lower()]["responses"][str(status)]
            self.assertEqual(got["content"], {"application/json": {"schema": {"$ref": "#/components/schemas/Warnings"}}},
                             f"{method} {path} {status}")
            self.assertIn((method, path), af.STORE_OPERATIONS, f"{method} {path} is a store operation")


class Settings(unittest.TestCase):
    """scripts/schemathesis.toml: the statuses added to schemathesis's
    defaults (in 4.34.3, checks/_checks.py), each for a rule of prose."""

    def config(self):
        import tomllib

        return tomllib.loads((HERE / "schemathesis.toml").read_text())

    def test_the_run_reads_the_settings_file(self):
        p = af.passes({"full": "k", "read": "r", "operator": "o", "inventory": "i", "none": None})[0]
        argv = af.st_command(p, "https://h:1", "/o.json", "/ca", "/r", DOC)
        self.assertEqual(argv[:4], ["st", "--config-file", str(HERE / "schemathesis.toml"), "run"], "before run")

    def test_the_global_statuses_are_the_defaults_and_412(self):
        checks = self.config()["checks"]
        self.assertEqual(checks["positive_data_acceptance"]["expected-statuses"],
                         sorted(POSITIVE + ["412"], key=POSITIVE_ORDER), "positive")
        self.assertEqual(sorted(checks["negative_data_rejection"]["expected-statuses"]),
                         sorted(NEGATIVE + ["412"]), "negative")

    def test_only_the_store_operations_turn_checks_off(self):
        # Their 200 and 201 document the Warnings body, which an answer
        # without warnings leaves out; store_answer_conforms runs both
        # checks on every other answer of the two operations.
        off = {}
        for entry in self.config()["operations"]:
            for name, check in entry["checks"].items():
                if check.get("enabled") is False:
                    off.setdefault(entry["include-name"], set()).add(name)
        want = {"content_type_conformance", "response_schema_conformance"}
        self.assertEqual(off, {f"{m} {p}": want for m, p in af.STORE_OPERATIONS}, "only these, only there")

    def test_every_entry_names_one_operation_of_the_document(self):
        # By its label, "METHOD /path": schemathesis 4.34.3 took an entry
        # with include-path and include-method for every operation of the
        # path and every operation of the method (fuzz run of 2026-11-27:
        # PUT /vcons/{uuid} got the GET entry's statuses).
        ops = {f"{m} {p}" for m, p in af.operations(DOC)}
        for entry in self.config()["operations"]:
            self.assertEqual(set(entry), {"include-name", "checks"}, entry)
            self.assertIn(entry["include-name"], ops, entry)

    def test_each_operation_has_one_entry_at_most(self):
        names = [e["include-name"] for e in self.config()["operations"]]
        self.assertEqual(len(names), len(set(names)), "one entry each")

    def test_each_entry_adds_only_the_statuses_its_rules_allow(self):
        for entry in self.config()["operations"]:
            op = tuple(entry["include-name"].split(" ", 1))
            got = entry["checks"]["positive_data_acceptance"]["expected-statuses"]
            added = set(got) - set(POSITIVE) - {"412"}
            self.assertTrue(added, f"{op}: an entry adds a status")
            self.assertEqual(set(POSITIVE) - set(got), set(), f"{op}: no default dropped")
            for status in added:
                allowed = ADDED.get(status, set()) | ADDED.get(status + "*", set())
                self.assertIn(op, allowed, f"{op} may not add {status}")

    def test_a_search_the_schema_allows_may_still_be_a_bad_query(self):
        # The text is 1 to 256 characters after trimming, a regex must
        # compile, the window ends after it starts and spans at most
        # search.max_window_days, scan and hits are at most the configured
        # ceilings (search.rs Query::from_json). Fuzz run of PR #324 at
        # 24bf362 locally: text "", parts [], since == until answered 400.
        entry = [e for e in self.config()["operations"] if e["include-name"] == "POST /vcons/search"]
        self.assertEqual(len(entry), 1, "one entry for POST /vcons/search")
        got = entry[0]["checks"]["positive_data_acceptance"]["expected-statuses"]
        self.assertIn("400", got, "bad-query is a rule of prose")

    def test_a_consent_route_may_answer_410_for_a_vcon_that_is_gone(self):
        # The vCon's state, not the request's data: a uuid the run deleted
        # is 410 on every consent route (fuzz run of PR #361).
        for name in ["GET", "PUT", "DELETE"]:
            label = f"{name} /vcons/{{uuid}}/consent"
            entries = [e for e in self.config()["operations"] if e["include-name"] == label]
            self.assertEqual(len(entries), 1, f"{label}: one entry")
            got = entries[0]["checks"]["positive_data_acceptance"]["expected-statuses"]
            self.assertIn("410", got, f"{label}: 410 may answer valid data")
            self.assertIn("410", DOC["paths"]["/vcons/{uuid}/consent"][name.lower()]["responses"],
                          f"{label}: the document lists 410")

    def test_the_renew_route_may_answer_410_for_a_vcon_that_is_gone(self):
        # A uuid the run deleted, or that expired, is 410: the vCon's state.
        label = "POST /vcons/{uuid}/renew"
        entries = [e for e in self.config()["operations"] if e["include-name"] == label]
        self.assertEqual(len(entries), 1, f"{label}: one entry")
        got = entries[0]["checks"]["positive_data_acceptance"]["expected-statuses"]
        self.assertIn("410", got, f"{label}: 410 may answer valid data")
        self.assertIn("410", DOC["paths"]["/vcons/{uuid}/renew"]["post"]["responses"],
                      f"{label}: the document lists 410")

    def test_every_check_is_enabled_by_the_file(self):
        self.assertIs(self.config()["checks"]["enabled"], True, "every check, as --checks all did")

    def test_a_limits_change_may_be_422_for_a_burst_without_its_rate(self):
        # A burst needs a rate of the tenant's own, in the same body or
        # set before (TenantLimits::check_bursts); a schema cannot read
        # what is stored. The operation's description states it.
        name = "PUT /admin/tenants/{id}/limits"
        entries = [e for e in self.config()["operations"] if e["include-name"] == name]
        self.assertEqual(len(entries), 1, f"{name}: one entry")
        got = entries[0]["checks"]["positive_data_acceptance"]["expected-statuses"]
        self.assertIn("422", got, f"{name}: 422 may answer schema-valid data")
        put = DOC["paths"]["/admin/tenants/{id}/limits"]["put"]["description"]
        self.assertIn("a burst without its rate is 422", put, "the rule is in the description")

    def test_a_missing_if_match_may_be_428(self):
        # RFC 6585: 428 is the answer to a request that must be
        # conditional and is not; PUT /vcons/{uuid} without If-Match.
        got = self.config()["checks"]["missing_required_header"]["expected-statuses"]
        self.assertEqual(sorted(got), sorted(MISSING_HEADER + ["428"]), "the defaults and 428")



# A stand-in for the server: `tenant create` and `key create` print what the
# real commands print, and `serve` answers on TLS with the config's
# certificate: 201 to a stored vCon and the repository's document at
# /openapi.json. Its log carries FAKE_SERVER_MARK; with FAKE_SERVER_STOP it
# stops at once instead.
FAKE_SERVER = r'''#!/usr/bin/env python3
import http.server, json, os, re, ssl, sys
args = sys.argv[1:]
if args[:2] == ["tenant", "create"]:
    print(json.dumps({"id": "0" * 32}))
elif args[:2] == ["key", "create"]:
    print(json.dumps({"token": "fake-token"}))
elif args[:1] == ["serve"]:
    print("log line " + os.environ["FAKE_SERVER_MARK"], file=sys.stderr, flush=True)
    if os.environ.get("FAKE_SERVER_STOP"):
        sys.exit(3)
    text = open(args[args.index("--config") + 1]).read()
    cert = re.search(r'(?m)^cert = "([^"]+)"', text).group(1)
    key = re.search(r'(?m)^key = "([^"]+)"', text).group(1)
    doc = open(os.environ["FAKE_SERVER_DOC"], "rb").read()

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            self.rfile.read(int(self.headers.get("Content-Length", 0)))
            self.send_response(201)
            self.send_header("Content-Length", "0")
            self.end_headers()

        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(doc)))
            self.end_headers()
            self.wfile.write(doc)

        def log_message(self, *a):
            pass

    httpd = http.server.HTTPServer(("127.0.0.1", 0), Handler)
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
    print(f"x serving listen=127.0.0.1:{httpd.server_address[1]}", file=sys.stderr, flush=True)
    httpd.serve_forever()
'''

# A stand-in for `st`: it exits with FAKE_ST_EXIT.
FAKE_ST = '#!/usr/bin/env python3\nimport os, sys\nsys.exit(int(os.environ["FAKE_ST_EXIT"]))\n'


class ServerConfig(unittest.TestCase):
    """The configuration run gives the server serves every operation the
    document lists. Search is off by default and answers 404 to every
    request then, before any key is read, so a run with it off fuzzed
    POST /vcons/search as a path no route serves and failed both
    schemathesis's missing-header check and auth_held (PR #324, run
    46805494356)."""

    def config(self):
        import tomllib

        work = pathlib.Path("/work/dir")
        return tomllib.loads(af.server_config(work))

    def ceiling(self, field):
        source = (ROOT / "crates/vcon-server/src/search.rs").read_text()
        block = source.split("pub const CEILING: Settings = Settings {", 1)[1].split("};", 1)[0]
        value = re.search(rf"^\s*{field}: ([0-9_]+),$", block, re.M)
        self.assertIsNotNone(value, f"search.rs CEILING has no {field}")
        return int(value.group(1).replace("_", ""))

    def test_the_document_lists_search(self):
        self.assertIn("/vcons/search", DOC["paths"], "the document no longer lists search")

    def test_search_is_on(self):
        self.assertIs(self.config().get("search", {}).get("enabled"), True, "search must be on")

    def test_the_inventory_is_on(self):
        self.assertIn("/admin/inventory", DOC["paths"], "the document no longer lists the inventory")
        self.assertIs(self.config().get("fleet", {}).get("inventory"), True, "the inventory must be on")

    def test_ci_fuzzes_a_server_built_with_the_inventory(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        job = ci.split("\n    name: API schema fuzz against a live server\n", 1)[1].split("\n  lean:\n", 1)[0]
        self.assertIn(
            "cargo build --locked -p vcon-server --features fleet\n", job,
            "without the feature the server refuses fleet.inventory = true",
        )

    def test_a_key_may_search_as_often_as_the_ceiling_lets_it(self):
        search = self.config().get("search", {})
        self.assertEqual(search.get("per_key_per_minute"), self.ceiling("per_key"), "per_key_per_minute")

    def test_a_tenant_may_search_as_often_as_the_ceiling_lets_it(self):
        search = self.config().get("search", {})
        self.assertEqual(search.get("per_tenant_per_minute"), self.ceiling("per_tenant"), "per_tenant_per_minute")

    def test_the_server_listens_on_a_free_loopback_port(self):
        self.assertEqual(self.config()["listen"], "127.0.0.1:0", "listen")

    def test_the_data_and_key_are_in_the_work_directory(self):
        config = self.config()
        self.assertEqual(config["data_dir"], "/work/dir/data", "data_dir")
        self.assertEqual(config["master_key"], "/work/dir/master.key", "master_key")

    def test_tls_uses_the_work_directorys_certificate(self):
        self.assertEqual(
            self.config()["tls"], {"cert": "/work/dir/cert.pem", "key": "/work/dir/key.pem"}, "tls"
        )


class ServerLog(unittest.TestCase):
    """run keeps the server's log as <reports>/server.log on every outcome,
    so CI's artifact shows what the server said about a failed request
    (run 46700414234 lost a connection the reports could not explain)."""

    def setUp(self):
        import os
        import tempfile

        self.dir = pathlib.Path(tempfile.mkdtemp(prefix="test-api-fuzz."))
        self.addCleanup(__import__("shutil").rmtree, self.dir, True)
        self.server = self.dir / "fake-server"
        self.server.write_text(FAKE_SERVER)
        self.st = self.dir / "fake-st"
        self.st.write_text(FAKE_ST)
        for f in (self.server, self.st):
            f.chmod(0o755)
        self.reports = self.dir / "reports"
        self.mark = f"mark-{os.getpid()}-{id(self)}"
        saved = dict(os.environ)
        self.addCleanup(lambda: (os.environ.clear(), os.environ.update(saved)))
        os.environ.update(FAKE_SERVER_MARK=self.mark, FAKE_SERVER_DOC=str(ROOT / "crates/vcon-server/openapi.json"))

    def run_fuzz(self, st_exit=0, stop=False):
        import contextlib
        import io
        import os

        os.environ["FAKE_ST_EXIT"] = str(st_exit)
        if stop:
            os.environ["FAKE_SERVER_STOP"] = "1"
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            try:
                return af.run(str(self.server), str(self.st), str(self.reports))
            except af.FuzzError as e:
                return e

    def kept(self):
        return (self.reports / "server.log").read_text()

    def test_a_passing_run_keeps_the_log(self):
        got = self.run_fuzz(st_exit=0)
        self.assertEqual(got, 0, f"every pass passed: {got}")
        self.assertIn(self.mark, self.kept())

    def test_a_failing_run_keeps_the_log(self):
        self.assertEqual(self.run_fuzz(st_exit=1), 1, "a pass failed")
        self.assertIn(self.mark, self.kept())

    def test_a_server_that_stops_leaves_its_log(self):
        got = self.run_fuzz(stop=True)
        self.assertIsInstance(got, af.FuzzError, "the server stopped")
        self.assertIn(self.mark, self.kept())

    def test_the_kept_log_is_the_whole_log(self):
        self.run_fuzz(st_exit=0)
        self.assertRegex(self.kept(), r"(?m)^x serving listen=127\.0\.0\.1:\d+$", "the line after the mark too")

    def test_a_log_that_cannot_be_kept_still_removes_the_work_dir(self):
        import contextlib
        import io
        import os
        from unittest import mock

        made = []
        real = af.tempfile.mkdtemp

        def mkdtemp(**kw):
            made.append(real(dir=self.dir, **kw))
            return made[-1]

        self.reports.write_text("a file where the directory goes")
        os.environ["FAKE_ST_EXIT"] = "0"
        with mock.patch.object(af.tempfile, "mkdtemp", mkdtemp), contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaises(OSError, msg="the log cannot be kept"):
                af.run(str(self.server), str(self.st), str(self.reports))
        self.assertEqual(len(made), 1, "one work dir")
        self.assertFalse(pathlib.Path(made[0]).exists(), "the work dir is removed all the same")

    def test_keep_copies_the_file_and_makes_the_directory(self):
        log = self.dir / "a.log"
        log.write_bytes(b"one\ntwo\n")
        af.keep_server_log(log, str(self.dir / "new" / "reports"))
        self.assertEqual((self.dir / "new" / "reports" / "server.log").read_bytes(), b"one\ntwo\n")

    def test_keep_without_a_log_writes_nothing(self):
        af.keep_server_log(self.dir / "absent.log", str(self.reports))
        self.assertFalse((self.reports / "server.log").exists(), "no log, no file")

    def test_keep_replaces_an_older_log(self):
        self.reports.mkdir()
        (self.reports / "server.log").write_text("old")
        log = self.dir / "a.log"
        log.write_text("new")
        af.keep_server_log(log, str(self.reports))
        self.assertEqual(self.kept(), "new")


def POSITIVE_ORDER(status):
    order = ["2xx", "3xx", "400", "401", "403", "404", "406", "409", "412", "422", "429", "5xx"]
    return order.index(status)


class Pinned(unittest.TestCase):
    def requirements(self):
        return (HERE / "schemathesis-requirements.txt").read_text()

    def test_schemathesis_is_pinned_exactly(self):
        self.assertRegex(self.requirements(), r"(?m)^schemathesis==\d+\.\d+\.\d+ \\$", "one exact version")

    def test_every_package_is_pinned_with_a_hash(self):
        text = self.requirements()
        blocks = [b for b in text.split("\n") if b and not b.startswith(" ") and not b.startswith("#")]
        for line in blocks:
            self.assertIn("==", line, f"{line} is exact")
        entries = text.split("==")[1:]
        for entry in entries:
            self.assertIn("--hash=sha256:", entry, "each package has its hashes")

    def test_the_job_installs_with_hashes_only_binaries_and_no_deps(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertIn("-r scripts/schemathesis-requirements.txt", ci, "the job uses the file")
        job = ci.split("  api-fuzz:", 1)[1].split("\n  ci-success:", 1)[0]
        for flag in ("--require-hashes", "--no-deps", "--only-binary :all:"):
            self.assertIn(flag, job, flag)


if __name__ == "__main__":
    unittest.main()
