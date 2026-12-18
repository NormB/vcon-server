# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The checks of this server that scripts/api_fuzz.py adds to every
schemathesis pass (SCHEMATHESIS_HOOKS=api_fuzz_hooks). Each one is a rule
of api_fuzz.py, which scripts/test_api_fuzz.py tests; this module only
hands schemathesis's answers to it. API_FUZZ_PASS names the pass and
API_FUZZ_MARKERS the run's markers file; the served document the pass
runs on, openapi.json, is beside it, and says which operations are
public.
"""

import json
import os
import pathlib

import schemathesis

import api_fuzz

PASS = os.environ.get("API_FUZZ_PASS", "")
if PASS not in api_fuzz.PASSES:
    raise api_fuzz.FuzzError(f"API_FUZZ_PASS is {PASS!r}, not one of {', '.join(api_fuzz.PASSES)}")
_MARKERS_FILE = pathlib.Path(os.environ["API_FUZZ_MARKERS"])
MARKERS = json.loads(_MARKERS_FILE.read_text())
DOC = json.loads(_MARKERS_FILE.with_name("openapi.json").read_text())


def _fail(why):
    if why:
        raise AssertionError(why)


@schemathesis.hook
def filter_query(ctx, query):
    """No `view` sent beside another parameter."""
    return api_fuzz.query_allowed(query)


@schemathesis.hook
def filter_body(ctx, body):
    """No idle limit above the absolute one sent to the settings."""
    op = ctx.operation
    return api_fuzz.body_allowed(op.method, op.path, body)


@schemathesis.hook
def map_headers(ctx, headers):
    """The Accept MCP's transport needs, on POST /mcp."""
    op = ctx.operation
    return api_fuzz.headers_for(op.method, op.path, headers)


@schemathesis.check
def tenant_bounds_held(ctx, response, case):
    """No answer carries the other tenant's vCon; no masked view content."""
    _fail(api_fuzz.leak_violation(response.content or b"", case.query, MARKERS))


@schemathesis.check
def scope_held(ctx, response, case):
    """A key with `read` alone changes and administers nothing."""
    _fail(api_fuzz.scope_violation(PASS, case.method.upper(), case.path, response.status_code, DOC))


@schemathesis.check
def store_answer_conforms(ctx, response, case):
    """content_type_conformance and response_schema_conformance on a store
    or a replace, but for the answer without warnings, which has no body."""
    if (case.method.upper(), case.path) not in api_fuzz.STORE_OPERATIONS:
        return None
    if api_fuzz.bodiless_store_answer(
        case.method, case.path, response.status_code, response.content, response.headers
    ):
        return None
    from schemathesis.specs.openapi import checks

    checks.content_type_conformance(ctx, response, case)
    return checks.response_schema_conformance(ctx, response, case)


@schemathesis.check
def auth_held(ctx, response, case):
    """Without a key, only the public operations answer anything but 401."""
    _fail(api_fuzz.auth_violation(PASS, case.method.upper(), case.path, response.status_code, DOC))
