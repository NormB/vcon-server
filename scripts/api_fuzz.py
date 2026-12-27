#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The API schema fuzz: schemathesis against a live server, driven by the
OpenAPI document that server serves.

  api_fuzz.py run --server BIN --st ST --reports DIR

makes a fresh server: a data directory, a master key, a CA and a server
certificate, two tenants, A and B, and five keys: one of A with every
tenant scope, one of A with `read` alone, one of B, an operator key, and
an operator key of the `inventory` scope alone.
It stores a vCon in each tenant; each carries a marker of its own, made
at random for the run, in its subject and dialog. It fetches
/openapi.json from the server with A's key and runs `st run` on that file
once per pass:

  full      A's key with every scope
  read      A's read-only key: an operation that changes or administers
            anything and answers 2xx fails (scope_violation)
  operator  the operator key
  inventory the operator key of the `inventory` scope, the one that
            GET /admin/inventory answers
  none      no key: an operation that needs a key and answers anything
            but 401 fails (auth_violation)

Every pass runs every check scripts/schemathesis.toml enables, all of
them (schemathesis's own: no 5xx, status codes,
content types, headers and bodies as the document says, refusal of
invalid data, auth enforced, and the rest) and the checks of
scripts/api_fuzz_hooks.py: no answer carries B's marker or uuid, and a
masked view (`view=masked`) never carries A's content marker
(leak_violation). The seed and the number of examples are fixed, and
schemathesis keeps no examples between runs, so a run is repeatable.

Exit 0 when every pass passed and the server logged no panic; 1 naming
each pass that failed; 2 when the server could not be made. Each pass
writes its JUnit and NDJSON reports under DIR/<pass>, and every run,
passed or failed, leaves the server's log as DIR/server.log.

Run with: python3 -I scripts/api_fuzz.py run ... (from anywhere); the
schemathesis tree is pinned with hashes in
scripts/schemathesis-requirements.txt. scripts/test_api_fuzz.py tests the
rules; CI's api-fuzz job runs the whole fuzz on a pull request from a
branch of this repository and every night (CI full).
"""

from __future__ import annotations

import argparse
import gzip
import json
import os
import pathlib
import re
import secrets
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent
METHODS = ("get", "put", "post", "delete", "patch", "head", "options", "trace")
SEED = 1
MAX_EXAMPLES = 50
REQUEST_TIMEOUT = 20
PASSES = ("full", "read", "operator", "inventory", "none")
# The operations a key with `read` alone may be answered 2xx on: the reads
# of the vCons, the key's own description, the health check and the
# document. /mcp answers JSON-RPC: a tool call the key's scopes refuse is
# an error inside a 200 answer, which this rule cannot see; the server's
# MCP tests hold the scopes of each tool.
READ_KEY_MAY = frozenset(
    {
        ("GET", "/vcons"),
        ("GET", "/vcons/{uuid}"),
        ("GET", "/key"),
        ("GET", "/health"),
        ("GET", "/openapi.json"),
        ("POST", "/mcp"),
    }
)
TENANT_SCOPES = ("write", "read", "delete", "legal", "audit", "tenant_admin")


class FuzzError(Exception):
    """The fuzz cannot run; the message says why."""


def operations(doc: dict) -> list[tuple[str, str]]:
    """Each (METHOD, path) of the document."""
    paths = doc.get("paths")
    if not paths:
        raise FuzzError("the OpenAPI document has no paths")
    return [(m.upper(), p) for p, item in paths.items() for m in item if m in METHODS]


def _security(doc: dict, method: str, path: str):
    op = doc["paths"][path][method.lower()]
    return op["security"] if "security" in op else doc.get("security", [])


def public_operations(doc: dict) -> set[tuple[str, str]]:
    """The operations that need no key: no requirement, or an empty one
    among them."""
    return {
        (m, p)
        for m, p in operations(doc)
        if not _security(doc, m, p) or any(not req for req in _security(doc, m, p))
    }


def _ok(status: int) -> bool:
    return 200 <= status < 300


def scope_violation(pass_name: str, method: str, path: str, status: int, doc: dict) -> str | None:
    """In the read pass: why an answer broke the key's scope, or None."""
    if pass_name != "read" or not _ok(status):
        return None
    if (method, path) in READ_KEY_MAY or (method, path) in public_operations(doc):
        return None
    return f"{method} {path} answered {status} to a key with `read` alone"


def auth_violation(pass_name: str, method: str, path: str, status: int, doc: dict) -> str | None:
    """In the pass without a key: why an answer broke the key rule, or
    None. The key is checked before anything else, so the one answer is
    401."""
    if pass_name != "none" or status == 401 or (method, path) in public_operations(doc):
        return None
    if (method, path) not in operations(doc):
        return None  # a method the path does not take: unsupported_method's probe
    return f"{method} {path} answered {status} without a key; it needs one, so the answer is 401"


def _is_masked(query) -> bool:
    if isinstance(query, dict):
        values = query.get("view")
        values = values if isinstance(values, list) else [values]
        return "masked" in values
    return "masked" in urllib.parse.parse_qs(query or "").get("view", [])


def leak_violation(body: bytes, query, markers: dict) -> str | None:
    """Why an answer's body broke the tenant bounds or the masked view,
    or None. A gzip body (application/vcon+gzip) is read unpacked."""
    if body[:2] == b"\x1f\x8b":
        try:
            body = gzip.decompress(body)
        except (OSError, EOFError):
            pass
    text = body.decode("utf-8", errors="replace").lower()
    for marker in markers["other_tenant"]:
        if marker.lower() in text:
            return f"the answer carries {marker}, of the other tenant"
    if _is_masked(query):
        for marker in markers["content"]:
            if marker.lower() in text:
                return f"the masked view carries {marker}, which is content"
    return None


def session_only_paths(doc: dict) -> list[str]:
    """The paths whose every operation takes a session cookie and no key.
    A request with both is refused (key-and-session), so the passes that
    send a key leave them out; the pass without a key runs them."""
    out = []
    for path, item in doc["paths"].items():
        reqs = [_security(doc, m.upper(), path) for m in item if m in METHODS]
        if reqs and all(r and all(set(req) == {"session"} for req in r) for r in reqs):
            out.append(path)
    return sorted(out)


def query_allowed(query) -> bool:
    """Whether to send a query: `view` must be the only parameter
    (http-api.md, "Masked view"), a rule OpenAPI cannot state."""
    return not (isinstance(query, dict) and "view" in query and len(query) > 1)


def body_allowed(method: str, path: str, body) -> bool:
    """Whether to send a body: PUT /tenant/settings refuses an idle limit
    above the absolute one (settings.rs), a rule across two fields that
    OpenAPI cannot state."""
    if (method.upper(), path) != ("PUT", "/tenant/settings") or not isinstance(body, dict):
        return True
    idle, absolute = body.get("session.idle_seconds"), body.get("session.absolute_seconds")
    if isinstance(idle, int) and isinstance(absolute, int):
        return idle <= absolute
    return True


# The store and replace answers whose body openapi.json documents, the
# Warnings schema, and that have no body and no Content-Type when the vCon
# has no warnings. OpenAPI cannot say that a documented body may be left
# out, so scripts/schemathesis.toml turns content_type_conformance and
# response_schema_conformance off for STORE_OPERATIONS, and
# api_fuzz_hooks.py runs both there itself, on every answer but this one.
STORE_OPERATIONS = frozenset({("POST", "/vcons"), ("PUT", "/vcons/{uuid}")})
BODILESS_ANSWERS = frozenset({("POST", "/vcons", 200), ("POST", "/vcons", 201), ("PUT", "/vcons/{uuid}", 200)})


def bodiless_store_answer(method: str, path: str, status: int, body: bytes, headers) -> bool:
    """Whether an answer is a store's or a replace's without warnings: a
    200 or 201 with no body and no Content-Type. `headers` maps lowercase
    names to lists of values, as schemathesis gives them."""
    if (method.upper(), path, status) not in BODILESS_ANSWERS:
        return False
    return not body and not (headers or {}).get("content-type")


MCP_ACCEPT = "application/json, text/event-stream"


def headers_for(method: str, path: str, headers):
    """The headers to send: POST /mcp names both media types MCP's
    transport needs (openapi.json says so in prose; a required Accept
    parameter would be a breaking change of the contract), unless the
    case gives an Accept of its own."""
    if (method.upper(), path) != ("POST", "/mcp"):
        return headers
    out = dict(headers or {})
    if not any(name.lower() == "accept" for name in out):
        out["Accept"] = MCP_ACCEPT
    return out


def new_markers() -> dict:
    """The run's markers: B's content and uuid, A's content."""
    raw = secrets.token_bytes(16)
    b = bytearray(raw)
    b[6] = b[6] & 0x0F | 0x40
    b[8] = b[8] & 0x3F | 0x80
    h = b.hex()
    uuid = f"{h[0:8]}-{h[8:12]}-{h[12:16]}-{h[16:20]}-{h[20:32]}"
    return {
        "other_tenant": [f"fuzz-b-{secrets.token_hex(10)}", uuid],
        "content": [f"fuzz-a-{secrets.token_hex(10)}"],
    }


def seed_vcon(uuid: str, marker: str) -> bytes:
    """A small vCon that carries `marker` in its subject and its dialog."""
    at = "2026-10-25T12:00:00Z"
    return json.dumps(
        {
            "created_at": at,
            "dialog": [
                {"body": f"dialog {marker}", "encoding": "none", "mediatype": "text/plain",
                 "parties": [0, 1], "start": at, "type": "text"}
            ],
            "parties": [
                {"mailto": "party01@example.com", "tel": "+1-555-0101"},
                {"mailto": "party02@example.com", "tel": "+1-555-0102"},
            ],
            "subject": f"api fuzz {marker}",
            "uuid": uuid,
            "vcon": "0.4.0",
        }
    ).encode()


def passes(keys: dict) -> list[dict]:
    """The passes, in order, each with its key (None: no key)."""
    missing = [name for name in PASSES if name not in keys]
    if missing:
        raise FuzzError(f"no key for the pass {', '.join(missing)}")
    return [{"name": name, "key": keys[name]} for name in PASSES]


def st_command(p: dict, url: str, schema: str, ca: str, reports: str, doc: dict | None = None) -> list[str]:
    """The `st run` command of pass `p`; with the document, a pass that
    sends a key leaves out its session-only paths."""
    if not url.startswith("https://"):
        raise FuzzError(f"{url}: the server listens on TLS only")
    argv = ["st", "--config-file", str(HERE / "schemathesis.toml"), "run", schema, "--url", url, "--tls-verify", ca,
            "--seed", str(SEED), "--max-examples", str(MAX_EXAMPLES), "--generation-database", "none",
            "--request-timeout", str(REQUEST_TIMEOUT), "--output-sanitize", "true", "--no-color"]
    if p["key"]:
        argv += ["-H", f"Authorization: Bearer {p['key']}"]
        for path in session_only_paths(doc) if doc else []:
            argv += ["--exclude-path", path]
    argv += ["--report", "junit,ndjson", "--report-dir", f"{reports}/{p['name']}"]
    return argv


def st_env(p: dict, markers_file: str, base: dict) -> dict:
    """The environment of pass `p`: the hooks module and its settings."""
    env = dict(base)
    env.update(
        SCHEMATHESIS_HOOKS="api_fuzz_hooks",
        API_FUZZ_PASS=p["name"],
        API_FUZZ_MARKERS=markers_file,
        PYTHONPATH=os.pathsep.join(x for x in (str(HERE), base.get("PYTHONPATH", "")) if x),
    )
    return env


# What follows makes a live server and runs schemathesis: CI's api-fuzz
# job runs it on each push to main; no unit test can (it needs the server
# and the pinned schemathesis).


def _run(argv, **kw) -> str:
    done = subprocess.run(argv, capture_output=True, text=True, timeout=120, check=False, **kw)
    if done.returncode != 0:
        raise FuzzError(f"{argv[0]} {argv[1] if len(argv) > 1 else ''} exited {done.returncode}: {done.stderr[-800:]}")
    return done.stdout


def _certificates(work: pathlib.Path) -> None:
    ossl = "openssl"
    _run([ossl, "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "1",
          "-subj", "/CN=vcon-server api fuzz CA", "-addext", "basicConstraints=critical,CA:TRUE",
          "-addext", "keyUsage=critical,keyCertSign,cRLSign",
          "-keyout", str(work / "ca.key"), "-out", str(work / "ca.pem")])
    _run([ossl, "req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
          "-subj", "/CN=localhost", "-keyout", str(work / "key.pem"), "-out", str(work / "server.csr")])
    (work / "server.ext").write_text(
        "subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\n"
        "keyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n"
    )
    _run([ossl, "x509", "-req", "-in", str(work / "server.csr"), "-CA", str(work / "ca.pem"),
          "-CAkey", str(work / "ca.key"), "-days", "1", "-extfile", str(work / "server.ext"),
          "-out", str(work / "cert.pem")])
    (work / "key.pem").chmod(0o600)


def _request(ctx, method, url, key, body=None):
    req = urllib.request.Request(url, data=body, method=method)
    req.add_header("Authorization", f"Bearer {key}")
    if body is not None:
        req.add_header("Content-Type", "application/vcon")
    with urllib.request.urlopen(req, context=ctx, timeout=REQUEST_TIMEOUT) as answer:
        return answer.status, answer.read()


def keep_server_log(log: pathlib.Path, reports: str) -> None:
    """Copy the server's log to <reports>/server.log, so a run's artifact
    shows what the server said about a request the reports cannot explain.
    No log (the server never started) writes nothing."""
    if not log.exists():
        return
    os.makedirs(reports, exist_ok=True)
    shutil.copyfile(log, os.path.join(reports, "server.log"))


def server_config(work: pathlib.Path) -> str:
    """The server's configuration: every operation the document lists is
    served. Search is off by default, and then answers 404 before any key
    is read, so it is turned on, at the ceilings of its rates
    (search.rs CEILING) so the run reaches its rules, not its limit. The
    inventory is off by default and answers the same way; it needs a
    server built with the cargo feature `fleet`."""
    return (
        f'listen = "127.0.0.1:0"\ndata_dir = "{work / "data"}"\nmaster_key = "{work / "master.key"}"\n\n'
        f'[tls]\ncert = "{work / "cert.pem"}"\nkey = "{work / "key.pem"}"\n\n'
        "[search]\nenabled = true\nper_key_per_minute = 600\nper_tenant_per_minute = 6000\n\n"
        "[fleet]\ninventory = true\n"
    )


def run(server: str, st: str, reports: str) -> int:
    work = pathlib.Path(tempfile.mkdtemp(prefix="vcon-api-fuzz."))
    proc = None
    try:
        (work / "data").mkdir()
        (work / "master.key").write_bytes(secrets.token_bytes(32))
        (work / "master.key").chmod(0o400)
        _certificates(work)
        config = work / "vcon-server.toml"
        config.write_text(server_config(work))
        cfg = ["--config", str(config)]
        tenant_a = json.loads(_run([server, "tenant", "create", "fuzz-a", *cfg]))["id"]
        tenant_b = json.loads(_run([server, "tenant", "create", "fuzz-b", *cfg]))["id"]
        scopes = [x for s in TENANT_SCOPES for x in ("--scope", s)]
        key = lambda *a: json.loads(_run([server, "key", "create", *a, *cfg]))["token"]  # noqa: E731
        keys = {
            "full": key("--tenant", tenant_a, *scopes, "--label", "fuzz-full"),
            "read": key("--tenant", tenant_a, "--scope", "read", "--label", "fuzz-read"),
            "operator": key("--operator", "--label", "fuzz-operator"),
            "inventory": key("--operator", "--scope", "inventory", "--label", "fuzz-inventory"),
            "none": None,
        }
        key_b = key("--tenant", tenant_b, *scopes, "--label", "fuzz-b")
        log = work / "server.log"
        with open(log, "w") as err:
            proc = subprocess.Popen([server, "serve", *cfg], stderr=err, stdout=subprocess.DEVNULL)
        port = None
        for _ in range(300):
            found = re.search(r" serving listen=127\.0\.0\.1:(\d+)$", log.read_text(), re.M)
            if found:
                port = found.group(1)
                break
            if proc.poll() is not None:
                raise FuzzError(f"the server stopped: {log.read_text()[-2000:]}")
            time.sleep(0.1)
        if not port:
            raise FuzzError("the server never said where it listens")
        url = f"https://localhost:{port}"
        ctx = ssl.create_default_context(cafile=str(work / "ca.pem"))
        markers = new_markers()
        a_uuid = new_markers()["other_tenant"][1]
        for k, uuid, marker in ((keys["full"], a_uuid, markers["content"][0]),
                                (key_b, markers["other_tenant"][1], markers["other_tenant"][0])):
            status, _ = _request(ctx, "POST", f"{url}/vcons", k, seed_vcon(uuid, marker))
            if status != 201:
                raise FuzzError(f"storing a seed vCon answered {status}")
        _, served = _request(ctx, "GET", f"{url}/openapi.json", keys["full"])
        schema = work / "openapi.json"
        schema.write_bytes(served)
        operations(json.loads(served))
        markers_file = work / "markers.json"
        markers_file.write_text(json.dumps(markers))
        failed = []
        for p in passes(keys):
            argv = st_command(p, url, str(schema), str(work / "ca.pem"), reports, json.loads(served))
            argv[0] = st
            print(f"api-fuzz: pass {p['name']}", flush=True)
            done = subprocess.run(argv, env=st_env(p, str(markers_file), dict(os.environ)), timeout=1500,
                                  check=False)
            if done.returncode != 0:
                failed.append(f"{p['name']} (st exited {done.returncode})")
        panics = [line for line in log.read_text().splitlines() if "panic" in line.lower()]
        if panics:
            failed.append(f"the server logged a panic: {panics[0][:300]}")
        if failed:
            print(f"api-fuzz: FAILED: {'; '.join(failed)}", file=sys.stderr)
            return 1
        print("api-fuzz: every pass passed", flush=True)
        return 0
    finally:
        if proc is not None:
            proc.terminate()
            try:
                proc.wait(timeout=30)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        try:
            keep_server_log(work / "server.log", reports)
        finally:
            shutil.rmtree(work, ignore_errors=True)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="api_fuzz.py")
    sub = parser.add_subparsers(dest="command", required=True)
    r = sub.add_parser("run")
    r.add_argument("--server", required=True)
    r.add_argument("--st", required=True)
    r.add_argument("--reports", required=True)
    args = parser.parse_args(argv)
    try:
        return run(os.path.realpath(args.server), args.st, os.path.realpath(args.reports))
    except (FuzzError, OSError, ValueError) as e:
        print(f"api-fuzz: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
