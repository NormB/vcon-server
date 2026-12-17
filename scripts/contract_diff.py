#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Classify the changes between two versions of vcon-server's contract.

website/content/docs/stability.md states what vcon-server keeps compatible.
This script compares an OLD and a NEW version of one surface and says which
changes break a client written against OLD:

    contract_diff.py --kind openapi  OLD.json NEW.json  # OpenAPI documents
    contract_diff.py --kind problems OLD_DIR  NEW_DIR   # problem-type pages
    contract_diff.py --kind cli      OLD.json NEW.json  # contract/cli.json
    contract_diff.py --kind config   OLD.json NEW.json  # contract/config.json
    contract_diff.py --kind mcp      OLD.json NEW.json  # contract/mcp.json
    contract_diff.py --kind env      OLD.json NEW.json  # contract/env.json
    contract_diff.py --kind formats  OLD.json NEW.json  # contract/formats.json
    contract_diff.py --kind audit    OLD.json NEW.json  # contract/audit.json
    contract_diff.py --against REF                      # this tree against REF

`--against` reads each surface at REF (`git show`, `git ls-tree`) and in
the work tree: crates/vcon-server/openapi.json, the pages of
website/content/problems/, and contract/cli.json, config.json, mcp.json,
env.json, formats.json and audit.json. A surface REF does not hold is
reported as "no baseline" and passes.

THE RULE. A schema is read from the side of the program that handles the
value:

- reader rule, for what the server sends (response bodies): breaking when a
  property disappears or stops being required; when a value can take a type
  the old schema did not allow (`null` included; no `type` allows every
  type); when a closed enum gains a value or loses its list; when a `const`
  changes. A new property is additive.
- writer rule, for what a client sends (request bodies, parameters):
  breaking when the server stops accepting a value it accepted: a type
  dropped, an enum value removed, an enum or a `const` where there was none,
  a bound tightened, a pattern or format changed, unknown members newly
  refused, a property removed or newly required. A changed or removed
  `default` is breaking too (a client that leaves the value out gets other
  behavior). A new optional property, a new enum value and a wider bound
  are additive.
- the document: breaking when an operation, a response status, a response
  media type or header, a parameter or a request media type disappears;
  when a parameter or the request body becomes required; when a security
  requirement an old client met is no longer accepted. New operations,
  statuses, optional parameters and headers are additive. `info` (whose
  `version` changes every release), descriptions and examples are not
  compared.
- problem types: a removed page of website/content/problems/ is breaking;
  a new one is additive.
- the command line (contract/cli.json, written by tests/cli_contract.rs
  from each command's `--help`), read as a script that runs the binary:
  breaking when a command, a flag, a short name or an argument disappears;
  when a flag or an argument becomes required, or a required one appears;
  when a flag starts or stops taking a value, or its value may no longer be
  left out; when a default changes or is removed; when a possible value is
  removed or a list of them is set; when a flag may no longer be repeated;
  when an exit code disappears, appears or changes its meaning. A new
  command, a new optional flag or argument, a new possible value and a
  stated default are additive. An argument is its place; the names of
  arguments and values are --help text and are not compared.
- the configuration file (contract/config.json, written by the lib test
  config::tests::contract from config.rs's FULL and LEAST files), read as
  a file written for the older release; every table refuses a key it does
  not know: breaking when a key disappears; when its type changes; when it
  becomes required, or a required key appears in a table an older file may
  have (the top level included); when a key required with its table
  becomes required in every file; when the default of an optional key
  changes or is removed. A new optional key, a required key in a new
  table, a key no longer required and a stated default are additive.
- the MCP tools (contract/mcp.json, written by the lib test
  mcp::tests::contract from `tools()`), read as a client that calls them:
  breaking when a tool disappears; when the scope it needs changes; when a
  hint becomes less safe (no longer read-only, now destructive, no longer
  idempotent, now reaching outside the server); and by the writer rule on
  its argument schema. A new tool, a safer hint and an argument change the
  writer rule allows are additive.
- the environment variables (contract/env.json, written by
  tests/env_contract.rs from a scan of the source and the table of
  stability.md), read as a deployment that sets them: breaking when a
  variable is no longer read, or its meaning or its reader changes (space
  and case of the text aside). A new variable is additive.
- the on-disk formats (contract/formats.json, written by tests/formats.rs
  from `FORMATS` and on-disk-format.md), read as the data an older release
  wrote and as a program that reads the files the server writes for it:
  breaking when a format is removed or no longer read back; when a version
  falls or changes its name; when the version of a format the server never
  reads (an export) rises; when the tests stop opening a release's data or
  the versions a release wrote are restated. A new format, a new release
  and a version step of a format the server reads back (it migrates the
  older data) are additive.
- the audit records (contract/audit.json, written by
  tests/audit_contract.rs from a record the log writes and
  audit-log-records.md), read as a program that reads the logs: breaking
  when a member or an action is removed; a new member or action is
  additive, so a reader must pass over an action it does not know.

A `oneOf`, `anyOf`, `allOf` or `not` that changes is reported as breaking,
because this script does not compare them, and a part it cannot compare is
never passed as unchanged. An enum that may grow says so with
`"x-vcon-server-open-enum": true` in both versions. Only local references
(`#/...`) are followed; any other is an error.

Prints one line per change, `breaking <where>: <what>` or `additive <where>:
<what>`, then a count (with `--against`, each line starts with the surface).
Exit 0: no breaking change. 1: at least one. 2: usage, read, git or
reference error; nothing was decided.
"""

from __future__ import annotations

import json
import os
import pathlib
import re
import subprocess
import sys
from dataclasses import dataclass

METHODS = ("get", "put", "post", "delete", "options", "head", "patch", "trace")
ALL_TYPES = frozenset({"string", "number", "integer", "boolean", "object", "array", "null"})
OPEN_ENUM = "x-vcon-server-open-enum"
COMPOSITION = ("allOf", "anyOf", "oneOf", "not")
# Bounds a writer meets: a larger lower bound or a smaller upper bound
# refuses a value the old schema accepted.
LOWER = ("minimum", "exclusiveMinimum", "minLength", "minItems", "minProperties")
UPPER = ("maximum", "exclusiveMaximum", "maxLength", "maxItems", "maxProperties")
OPENAPI_PATH = "crates/vcon-server/openapi.json"
PROBLEMS_PATH = "website/content/problems"
CLI_PATH = "contract/cli.json"
CONFIG_PATH = "contract/config.json"
MCP_PATH = "contract/mcp.json"
ENV_PATH = "contract/env.json"
FORMATS_PATH = "contract/formats.json"
AUDIT_PATH = "contract/audit.json"
UNSET = object()


class ContractError(Exception):
    """A snapshot this script cannot read as a contract."""


@dataclass(frozen=True)
class Change:
    kind: str  # "breaking" or "additive"
    path: str
    message: str


def _resolve(node, root):
    """`node` with every top-level local `$ref` followed, and the refs followed."""
    refs = []
    while isinstance(node, dict) and "$ref" in node:
        ref = node["$ref"]
        if not isinstance(ref, str) or not ref.startswith("#"):
            raise ContractError(f"reference {ref!r} is not local to the document")
        if ref in refs:
            return node, tuple(refs)
        refs.append(ref)
        target = root
        for part in ref[1:].split("/")[1:]:
            part = part.replace("~1", "/").replace("~0", "~")
            if not isinstance(target, dict) or part not in target:
                raise ContractError(f"reference {ref!r} does not resolve")
            target = target[part]
        node = target
    return node, tuple(refs)


def _value_type(v) -> str:
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "boolean"
    if isinstance(v, int):
        return "integer"
    if isinstance(v, float):
        return "number"
    if isinstance(v, str):
        return "string"
    return "array" if isinstance(v, list) else "object"


def _types(s) -> frozenset:
    """The JSON types a value of schema `s` can have."""
    if s is True or not isinstance(s, dict):
        return ALL_TYPES
    t = s.get("type")
    if t is None:
        # Without `type`, a value list still limits the types to its values'.
        if "const" in s:
            return frozenset({_value_type(s["const"])})
        if "enum" in s:
            return frozenset(_value_type(v) for v in s["enum"])
        return ALL_TYPES
    ts = frozenset([t] if isinstance(t, str) else t)
    # Every integer is a number.
    return ts | ({"integer"} if "number" in ts else set())


def _canon(v) -> str:
    return json.dumps(v, sort_keys=True)


def _reader(o: dict, n: dict, path: str, out: list) -> None:
    """The checks of the reader rule on one node (not its children)."""
    added = sorted(_types(n) - _types(o))
    if added:
        out.append(Change("breaking", path, f"may now be of type {', '.join(added)}"))
    if "const" in o and n.get("const", UNSET) != o["const"]:
        out.append(Change("breaking", path, f"const {o['const']!r} changed"))
    if "enum" in o:
        if "enum" not in n:
            out.append(Change("breaking", path, "enum list removed"))
        else:
            grown = [v for v in n["enum"] if v not in o["enum"]]
            if grown and not (o.get(OPEN_ENUM) is True and n.get(OPEN_ENUM) is True):
                out.append(Change("breaking", path, f"closed enum gained {grown!r}"))


def _writer(o: dict, n: dict, path: str, out: list) -> None:
    """The checks of the writer rule on one node (not its children)."""
    dropped = sorted(_types(o) - _types(n))
    if dropped:
        out.append(Change("breaking", path, f"no longer accepts {', '.join(dropped)}"))
    if "const" in n and o.get("const", UNSET) != n["const"]:
        out.append(Change("breaking", path, f"now accepts only {n['const']!r}"))
    if "enum" in n:
        if "enum" not in o:
            out.append(Change("breaking", path, f"now accepts only {n['enum']!r}"))
        else:
            lost = [v for v in o["enum"] if v not in n["enum"]]
            grown = [v for v in n["enum"] if v not in o["enum"]]
            if lost:
                out.append(Change("breaking", path, f"no longer accepts {lost!r}"))
            if grown:
                out.append(Change("additive", path, f"accepts more values: {grown!r}"))
    for kw in LOWER:
        if kw in n and (kw not in o or n[kw] > o[kw]):
            was = f" from {o[kw]!r}" if kw in o else ""
            out.append(Change("breaking", path, f"{kw} raised{was} to {n[kw]!r}"))
    for kw in UPPER:
        if kw in n and (kw not in o or n[kw] < o[kw]):
            was = f" from {o[kw]!r}" if kw in o else ""
            out.append(Change("breaking", path, f"{kw} lowered{was} to {n[kw]!r}"))
    for kw in ("pattern", "format"):
        if kw in n and o.get(kw, UNSET) != n[kw]:
            out.append(Change("breaking", path, f"{kw} changed"))
    if n.get("uniqueItems") is True and o.get("uniqueItems") is not True:
        out.append(Change("breaking", path, "items must now be unique"))
    if n.get("additionalProperties") is False and o.get("additionalProperties", True) is not False:
        out.append(Change("breaking", path, "unknown members are now refused"))
    if "default" in o:
        if "default" not in n:
            out.append(Change("breaking", path, f"default {o['default']!r} removed"))
        elif n["default"] != o["default"]:
            out.append(Change("breaking", path, f"default changed from {o['default']!r} to {n['default']!r}"))
    elif "default" in n:
        out.append(Change("additive", path, f"default stated: {n['default']!r}"))


def schema_changes(old, new, old_root, new_root, path="$", side="reader", _seen=frozenset()) -> list[Change]:
    """Every change from `old` to `new`, read by `side`: "reader" for a value
    the server sends, "writer" for a value a client sends."""
    o, o_refs = _resolve(old, old_root)
    n, n_refs = _resolve(new, new_root)
    seen = _seen
    if o_refs or n_refs:
        # `seen` holds the reference pairs of this node's ancestors only, so a
        # pair met again is a cycle and ends here, while two sibling
        # properties that use one definition are both compared.
        pair = (o_refs[-1:], n_refs[-1:])
        if pair in seen:
            return []
        seen = seen | {pair}
    out: list[Change] = []
    if not (isinstance(o, dict) and isinstance(n, dict)):
        if _types(n) != _types(o):
            (_reader if side == "reader" else _writer)(o if isinstance(o, dict) else {},
                                                      n if isinstance(n, dict) else {}, path, out)
        return out
    (_reader if side == "reader" else _writer)(o, n, path, out)
    for kw in COMPOSITION:
        if _canon(o.get(kw)) != _canon(n.get(kw)):
            out.append(Change("breaking", path, f"{kw} changed, and it is not compared"))

    o_props = o.get("properties") or {}
    n_props = n.get("properties") or {}
    o_req = set(o.get("required") or [])
    n_req = set(n.get("required") or [])
    for name in sorted(set(o_props) | set(n_props)):
        sub = f"{path}.{name}"
        if name not in n_props:
            out.append(Change("breaking", sub, "property removed"))
        elif name not in o_props:
            if side == "writer" and name in n_req:
                out.append(Change("breaking", sub, "required property added"))
            else:
                out.append(Change("additive", sub, "optional property added" if side == "writer" else "property added"))
        else:
            if side == "reader" and name in o_req and name not in n_req:
                out.append(Change("breaking", sub, "no longer required, so it may be absent"))
            if side == "writer" and name in n_req and name not in o_req:
                out.append(Change("breaking", sub, "became required"))
            out.extend(schema_changes(o_props[name], n_props[name], old_root, new_root, sub, side, seen))

    if "items" in o and "items" in n:
        out.extend(schema_changes(o["items"], n["items"], old_root, new_root, f"{path}[]", side, seen))
    o_add, n_add = o.get("additionalProperties"), n.get("additionalProperties")
    if isinstance(o_add, dict) and isinstance(n_add, dict):
        out.extend(schema_changes(o_add, n_add, old_root, new_root, f"{path}.*", side, seen))
    return out


def _template(path: str) -> tuple[str, list[str]]:
    """The path with each `{name}` as `{}`, and the names in order."""
    names = re.findall(r"\{([^}]*)\}", path)
    return re.sub(r"\{[^}]*\}", "{}", path), names


def _params(item: dict, operation: dict, path: str, root: dict) -> dict:
    """The operation's parameters, path-level ones included (an operation's
    own replaces one of the path's with the same key), keyed (in, name).
    A header name has no case; a path parameter is keyed by its place in
    the template, so a renamed template variable is the same parameter."""
    _, names = _template(path)
    out = {}
    for p in list(item.get("parameters") or []) + list(operation.get("parameters") or []):
        p, _ = _resolve(p, root)
        where, name = p.get("in"), str(p.get("name"))
        if where == "header":
            name = name.lower()
        key = (where, f"#{names.index(name)}" if where == "path" and name in names else name)
        out[key] = (name, where == "path" or bool(p.get("required")), p.get("schema"))
    return out


def _alternatives(requirements) -> dict:
    """Each security alternative, keyed by a canonical form, with its name."""
    reqs = requirements if requirements else [{}]
    return {_canon(r): (" + ".join(sorted(r)) or "none") for r in reqs}


def _media(container: dict) -> dict:
    return (container or {}).get("content") or {}


def _headers(response: dict) -> dict:
    return {str(k).lower(): v for k, v in (response.get("headers") or {}).items()}


def _body_changes(o_body, n_body, old, new, where, out):
    o_body = _resolve(o_body, old)[0] if o_body is not None else None
    n_body = _resolve(n_body, new)[0] if n_body is not None else None
    bwhere = f"{where} body"
    if o_body is None and n_body is None:
        return
    if n_body is None:
        out.append(Change("breaking", bwhere, "request body removed"))
        return
    if o_body is None:
        if n_body.get("required"):
            out.append(Change("breaking", bwhere, "required request body added"))
        else:
            out.append(Change("additive", bwhere, "optional request body added"))
        return
    if n_body.get("required") and not o_body.get("required"):
        out.append(Change("breaking", bwhere, "request body became required"))
    o_m, n_m = _media(o_body), _media(n_body)
    for media in sorted(set(o_m) | set(n_m)):
        mwhere = f"{bwhere} {media}"
        if media not in n_m:
            out.append(Change("breaking", mwhere, "media type removed"))
        elif media not in o_m:
            out.append(Change("additive", mwhere, "media type added"))
        elif "schema" in o_m[media] and "schema" in n_m[media]:
            out.extend(schema_changes(o_m[media]["schema"], n_m[media]["schema"], old, new,
                                      f"{mwhere} $", "writer"))


def _response_changes(o_res, n_res, old, new, where, out):
    o_res, n_res = _resolve(o_res, old)[0], _resolve(n_res, new)[0]
    o_m, n_m = _media(o_res), _media(n_res)
    for media in sorted(set(o_m) | set(n_m)):
        mwhere = f"{where} {media}"
        if media not in n_m:
            out.append(Change("breaking", mwhere, "media type removed"))
        elif media not in o_m:
            out.append(Change("additive", mwhere, "media type added"))
        elif "schema" in o_m[media] and "schema" in n_m[media]:
            out.extend(schema_changes(o_m[media]["schema"], n_m[media]["schema"], old, new,
                                      f"{mwhere} $", "reader"))
        elif "schema" in o_m[media]:
            out.append(Change("breaking", mwhere, "body schema removed"))
    o_h, n_h = _headers(o_res), _headers(n_res)
    for name in sorted(set(o_h) | set(n_h)):
        hwhere = f"{where} header {name}"
        if name not in n_h:
            out.append(Change("breaking", hwhere, "header removed"))
        elif name not in o_h:
            out.append(Change("additive", hwhere, "header added"))
        else:
            o_s = _resolve(o_h[name], old)[0].get("schema")
            n_s = _resolve(n_h[name], new)[0].get("schema")
            if o_s is not None and n_s is not None:
                out.extend(schema_changes(o_s, n_s, old, new, f"{hwhere} $", "reader"))


def openapi_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, read as the API a client calls."""
    for d in (old, new):
        if not isinstance(d, dict) or not isinstance(d.get("paths"), dict):
            raise ContractError("an OpenAPI document has no `paths` object")
    out: list[Change] = []

    def ops(d):
        found = {}
        for p, item in d["paths"].items():
            item = _resolve(item, d)[0]
            for m in METHODS:
                if m in item:
                    found[(m.upper(), _template(p)[0])] = (p, item, item[m])
        return found

    o_ops, n_ops = ops(old), ops(new)
    for key in sorted(set(o_ops) | set(n_ops), key=lambda k: (k[1], k[0])):
        shown = (n_ops.get(key) or o_ops[key])[0]
        where = f"{key[0]} {shown}"
        if key not in n_ops:
            out.append(Change("breaking", where, "operation removed"))
            continue
        if key not in o_ops:
            out.append(Change("additive", where, "operation added"))
            continue
        (o_path, o_item, o_op), (n_path, n_item, n_op) = o_ops[key], n_ops[key]

        o_sec = _alternatives(o_op["security"] if "security" in o_op else old.get("security"))
        n_sec = _alternatives(n_op["security"] if "security" in n_op else new.get("security"))
        for k in sorted(set(o_sec) - set(n_sec)):
            out.append(Change("breaking", where, f"security requirement {o_sec[k]} no longer accepted"))
        for k in sorted(set(n_sec) - set(o_sec)):
            out.append(Change("additive", where, f"security requirement {n_sec[k]} accepted"))

        o_par, n_par = _params(o_item, o_op, o_path, old), _params(n_item, n_op, n_path, new)
        for pk in sorted(set(o_par) | set(n_par), key=lambda k: (str(k[0]), str(k[1]))):
            name, required, schema = n_par.get(pk) or o_par[pk]
            pwhere = f"{where} {pk[0]} {name}"
            if pk not in n_par:
                out.append(Change("breaking", pwhere, "parameter removed"))
            elif pk not in o_par:
                if required:
                    out.append(Change("breaking", pwhere, "required parameter added"))
                else:
                    out.append(Change("additive", pwhere, "optional parameter added"))
            else:
                if required and not o_par[pk][1]:
                    out.append(Change("breaking", pwhere, "parameter became required"))
                o_s = o_par[pk][2]
                if o_s is not None and schema is not None:
                    out.extend(schema_changes(o_s, schema, old, new, f"{pwhere} $", "writer"))

        _body_changes(o_op.get("requestBody"), n_op.get("requestBody"), old, new, where, out)

        o_res, n_res = o_op.get("responses") or {}, n_op.get("responses") or {}
        for status in sorted(set(o_res) | set(n_res)):
            swhere = f"{where} {status}"
            if status not in n_res:
                out.append(Change("breaking", swhere, "response removed"))
            elif status not in o_res:
                out.append(Change("additive", swhere, "response added"))
            else:
                _response_changes(o_res[status], n_res[status], old, new, swhere, out)
    return out


def problem_slugs(names) -> set:
    """The problem types a directory listing of website/content/problems/
    holds: each `<slug>.md` but the section's `_index.md`."""
    return {n[:-3] for n in names if n.endswith(".md") and not n.startswith("_")}


def problem_changes(old: set, new: set) -> list[Change]:
    out = [Change("breaking", f"problems/{s}", "problem type removed") for s in sorted(set(old) - set(new))]
    out += [Change("additive", f"problems/{s}", "problem type added") for s in sorted(set(new) - set(old))]
    return out


def _cli_snapshot(d) -> None:
    """Refuses `d` unless it has the shape tests/cli_contract.rs writes."""
    if not isinstance(d, dict) or not isinstance(d.get("commands"), dict):
        raise ContractError("a command line snapshot has no `commands` object")
    if not isinstance(d.get("exit_codes"), dict):
        raise ContractError("a command line snapshot has no `exit_codes` object")
    for name, command in d["commands"].items():
        if not (isinstance(command, dict) and isinstance(command.get("flags"), dict)
                and isinstance(command.get("arguments"), list)):
            raise ContractError(f"command {name!r} of a command line snapshot has no `flags` object "
                                "or no `arguments` list")


def _value_changes(o: dict, n: dict, where: str, out: list) -> None:
    """What a flag's or an argument's value accepts: its default and its
    list of possible values, by the writer rule."""
    if o.get("default") is not None:
        if n.get("default") is None:
            out.append(Change("breaking", where, f"default {o['default']!r} removed"))
        elif n["default"] != o["default"]:
            out.append(Change("breaking", where, f"default changed from {o['default']!r} to {n['default']!r}"))
    elif n.get("default") is not None:
        out.append(Change("additive", where, f"default stated: {n['default']!r}"))
    o_vals, n_vals = o.get("values"), n.get("values")
    if o_vals is None and n_vals is not None:
        out.append(Change("breaking", where, f"now accepts only {n_vals!r}"))
    elif o_vals is not None and n_vals is None:
        out.append(Change("additive", where, "accepts any value"))
    elif o_vals is not None:
        lost = [v for v in o_vals if v not in n_vals]
        grown = [v for v in n_vals if v not in o_vals]
        if lost:
            out.append(Change("breaking", where, f"no longer accepts {lost!r}"))
        if grown:
            out.append(Change("additive", where, f"accepts more values: {grown!r}"))
    if o.get("repeated") and not n.get("repeated"):
        out.append(Change("breaking", where, "may no longer be repeated"))
    elif n.get("repeated") and not o.get("repeated"):
        out.append(Change("additive", where, "may now be repeated"))


def _flag_changes(o: dict, n: dict, where: str, out: list) -> None:
    if n.get("required") and not o.get("required"):
        out.append(Change("breaking", where, "became required"))
    elif o.get("required") and not n.get("required"):
        out.append(Change("additive", where, "no longer required"))
    o_short, n_short = o.get("short"), n.get("short")
    if o_short is not None and n_short is None:
        out.append(Change("breaking", where, f"short name {o_short} removed"))
    elif o_short is not None and n_short != o_short:
        out.append(Change("breaking", where, f"short name {o_short} changed to {n_short}"))
    elif o_short is None and n_short is not None:
        out.append(Change("additive", where, f"short name {n_short} added"))
    o_val, n_val = o.get("value"), n.get("value")
    if o_val is not None and n_val is None:
        out.append(Change("breaking", where, "no longer takes a value"))
    elif o_val is None and n_val is not None:
        out.append(Change("breaking", where, "now takes a value"))
    elif o_val is not None:
        # `[<X>]` is a value that may be left out; the name inside is
        # --help text.
        o_opt, n_opt = o_val.startswith("["), n_val.startswith("[")
        if o_opt and not n_opt:
            out.append(Change("breaking", where, "its value may no longer be left out"))
        elif n_opt and not o_opt:
            out.append(Change("additive", where, "its value may now be left out"))
    _value_changes(o, n, where, out)


def _meaning(text) -> str:
    return " ".join(str(text).split()).lower()


def cli_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, two snapshots of the command line
    (contract/cli.json), read as a script that runs vcon-server."""
    for d in (old, new):
        _cli_snapshot(d)
    out: list[Change] = []
    o_cmds, n_cmds = old["commands"], new["commands"]
    for name in sorted(set(o_cmds) | set(n_cmds)):
        if name not in n_cmds:
            out.append(Change("breaking", name, "command removed"))
            continue
        if name not in o_cmds:
            out.append(Change("additive", name, "command added"))
            continue
        o_flags, n_flags = o_cmds[name]["flags"], n_cmds[name]["flags"]
        for f in sorted(set(o_flags) | set(n_flags)):
            where = f"{name} {f}"
            if f not in n_flags:
                out.append(Change("breaking", where, "flag removed"))
            elif f not in o_flags:
                if n_flags[f].get("required"):
                    out.append(Change("breaking", where, "required flag added"))
                else:
                    out.append(Change("additive", where, "optional flag added"))
            else:
                _flag_changes(o_flags[f], n_flags[f], where, out)
        # An argument is its place on the command line; its name is --help text.
        o_args, n_args = o_cmds[name]["arguments"], n_cmds[name]["arguments"]
        for i in range(max(len(o_args), len(n_args))):
            where = f"{name} <{i + 1}>"
            if i >= len(n_args):
                out.append(Change("breaking", where, "argument removed"))
            elif i >= len(o_args):
                if n_args[i].get("required"):
                    out.append(Change("breaking", where, "required argument added"))
                else:
                    out.append(Change("additive", where, "optional argument added"))
            else:
                if n_args[i].get("required") and not o_args[i].get("required"):
                    out.append(Change("breaking", where, "became required"))
                elif o_args[i].get("required") and not n_args[i].get("required"):
                    out.append(Change("additive", where, "no longer required"))
                _value_changes(o_args[i], n_args[i], where, out)
    o_codes, n_codes = old["exit_codes"], new["exit_codes"]
    for code in sorted(set(o_codes) | set(n_codes), key=lambda c: (len(c), c)):
        where = f"exit {code}"
        if code not in n_codes:
            out.append(Change("breaking", where, "exit code removed"))
        elif code not in o_codes:
            # A script that tells the codes apart knows only the older ones.
            out.append(Change("breaking", where, "exit code added, which a script written for the older release "
                                                 "does not know"))
        elif _meaning(o_codes[code]) != _meaning(n_codes[code]):
            out.append(Change("breaking", where, f"meaning changed from {o_codes[code]!r} to {n_codes[code]!r}"))
    return out


REQUIRED_STATES = ("always", "with its table", "no")


def _config_snapshot(d) -> None:
    """Refuses `d` unless it has the shape config.rs's contract test writes."""
    if not isinstance(d, dict) or not isinstance(d.get("keys"), dict):
        raise ContractError("a configuration snapshot has no `keys` object")
    for name, entry in d["keys"].items():
        if not (isinstance(entry, dict) and isinstance(entry.get("type"), str)
                and entry.get("required") in REQUIRED_STATES
                and (entry.get("default") is None or isinstance(entry.get("default"), str))):
            raise ContractError(f"key {name!r} of a configuration snapshot has no `type`, a `required` other "
                                f"than {', '.join(REQUIRED_STATES)}, or a `default` that is not text or null")


def _table(key: str) -> str:
    """The dotted table of `key`: "" for a key at the top of the file."""
    return key.rsplit(".", 1)[0] if "." in key else ""


def config_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, two snapshots of the configuration
    file (contract/config.json), read as a file written for `old`. Every
    table refuses a key it does not know, so a file written for `old` holds
    only `old`'s keys."""
    for d in (old, new):
        _config_snapshot(d)
    out: list[Change] = []
    o_keys, n_keys = old["keys"], new["keys"]
    for name in sorted(set(o_keys) | set(n_keys)):
        if name not in n_keys:
            out.append(Change("breaking", name, "key removed: a file that sets it no longer loads"))
            continue
        n = n_keys[name]
        if name not in o_keys:
            table = _table(name)
            if n["required"] == "always":
                out.append(Change("breaking", name, "required key added"))
            elif n["required"] == "no":
                out.append(Change("additive", name, "optional key added"))
            elif table == "" or any(k.startswith(table + ".") for k in o_keys):
                out.append(Change("breaking", name, "required key added to a table an older file may have"))
            else:
                out.append(Change("additive", name, "key added in a new table"))
            continue
        o = o_keys[name]
        if o["type"] != n["type"]:
            out.append(Change("breaking", name, f"type changed from {o['type']!r} to {n['type']!r}"))
        rank = {state: i for i, state in enumerate(REQUIRED_STATES)}
        if rank[n["required"]] < rank[o["required"]]:
            if o["required"] == "no":
                out.append(Change("breaking", name, "became required"))
            else:
                out.append(Change("breaking", name, "now required in a file without its table"))
            continue
        if rank[n["required"]] > rank[o["required"]]:
            out.append(Change("additive", name, "no longer required"))
            continue
        if n["required"] != "no":
            continue
        # Decision (vii): a file that leaves the key out gets other behavior.
        o_def, n_def = o["default"], n["default"]
        if o_def is not None and n_def is None:
            out.append(Change("breaking", name, f"default {o_def!r} removed"))
        elif o_def is not None and n_def != o_def:
            out.append(Change("breaking", name, f"default changed from {o_def!r} to {n_def!r}"))
        elif o_def is None and n_def is not None:
            out.append(Change("additive", name, f"default stated: {n_def!r}"))
    return out


def git_runner(root, env=None):
    """A function that runs `git <args>` in `root`: (exit code, stdout)."""
    def run(args):
        r = subprocess.run(["git", *args], cwd=root, env=env, capture_output=True, text=True, timeout=120)
        return r.returncode, r.stdout
    return run


HINTS = ("destructive", "idempotent", "open_world", "read_only")
# Each hint's safe value, and what a change away from it and back says.
SAFE_HINTS = {
    "read_only": (True, "no longer read-only", "now read-only"),
    "destructive": (False, "now destructive", "no longer destructive"),
    "idempotent": (True, "no longer idempotent", "now idempotent"),
    "open_world": (False, "now reaches outside the server", "no longer reaches outside the server"),
}


def _mcp_snapshot(d) -> None:
    """Refuses `d` unless it has the shape mcp/tests.rs's contract test writes."""
    if not isinstance(d, dict) or not isinstance(d.get("tools"), dict):
        raise ContractError("an MCP snapshot has no `tools` object")
    for name, tool in d["tools"].items():
        if not (isinstance(tool, dict) and isinstance(tool.get("arguments"), dict)
                and isinstance(tool.get("hints"), dict)
                and all(isinstance(tool["hints"].get(h), bool) for h in HINTS)
                and isinstance(tool.get("scope"), str)):
            raise ContractError(f"tool {name!r} of an MCP snapshot has no `arguments` object, four boolean "
                                "`hints` or a `scope`")


def mcp_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, two snapshots of the MCP tools
    (contract/mcp.json), read as a client written for `old` that calls
    them: its arguments by the writer rule, each tool's `$ref`s resolved in
    its own schema."""
    for d in (old, new):
        _mcp_snapshot(d)
    out: list[Change] = []
    o_tools, n_tools = old["tools"], new["tools"]
    for name in sorted(set(o_tools) | set(n_tools)):
        if name not in n_tools:
            out.append(Change("breaking", name, "tool removed"))
            continue
        if name not in o_tools:
            out.append(Change("additive", name, "tool added"))
            continue
        o, n = o_tools[name], n_tools[name]
        if o["scope"] != n["scope"]:
            out.append(Change("breaking", name, f"needs the scope {n['scope']!r} where it needed {o['scope']!r}"))
        for hint, (safe, worse, better) in SAFE_HINTS.items():
            was, now = o["hints"][hint], n["hints"][hint]
            if was == safe and now != safe:
                out.append(Change("breaking", name, worse))
            elif was != safe and now == safe:
                out.append(Change("additive", name, better))
        out.extend(schema_changes(o["arguments"], n["arguments"], o["arguments"], n["arguments"],
                                  f"{name} $", "writer"))
    return out


def _env_snapshot(d) -> None:
    """Refuses `d` unless it has the shape tests/env_contract.rs writes."""
    if not isinstance(d, dict) or not isinstance(d.get("variables"), dict):
        raise ContractError("an environment snapshot has no `variables` object")
    for name, entry in d["variables"].items():
        if not (isinstance(entry, dict) and isinstance(entry.get("meaning"), str)
                and isinstance(entry.get("read_by"), str)):
            raise ContractError(f"variable {name!r} of an environment snapshot has no text `meaning` or `read_by`")


def env_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, two snapshots of the environment
    variables the server reads (contract/env.json), read as a deployment
    written for `old` that sets them."""
    for d in (old, new):
        _env_snapshot(d)
    out: list[Change] = []
    o_vars, n_vars = old["variables"], new["variables"]
    for name in sorted(set(o_vars) | set(n_vars)):
        if name not in n_vars:
            out.append(Change("breaking", name, "variable no longer read, so a setting of it no longer acts"))
            continue
        if name not in o_vars:
            out.append(Change("additive", name, "variable added"))
            continue
        o, n = o_vars[name], n_vars[name]
        if _meaning(o["meaning"]) != _meaning(n["meaning"]):
            out.append(Change("breaking", name, f"meaning changed from {o['meaning']!r} to {n['meaning']!r}"))
        if _meaning(o["read_by"]) != _meaning(n["read_by"]):
            out.append(Change("breaking", name, f"now read by {n['read_by']!r} where it was read by {o['read_by']!r}"))
    return out


def _formats_snapshot(d) -> None:
    """Refuses `d` unless it has the shape tests/formats.rs's contract test
    writes."""
    if not (isinstance(d, dict) and isinstance(d.get("formats"), dict) and isinstance(d.get("releases"), dict)):
        raise ContractError("a formats snapshot has no `formats` or `releases` object")
    for name, entry in d["formats"].items():
        if not (isinstance(entry, dict) and isinstance(entry.get("version"), str)
                and isinstance(entry.get("read_back"), bool)):
            raise ContractError(f"format {name!r} of a formats snapshot has no text `version` or boolean `read_back`")
    for release, wrote in d["releases"].items():
        if not (isinstance(wrote, dict) and all(isinstance(v, str) for v in wrote.values())):
            raise ContractError(f"release {release!r} of a formats snapshot is not a map of format to version")


def _step(version: str):
    """A version as (its name, its number): `vcon-server.parquet-storage/1`
    is ("vcon-server.parquet-storage/", 1), `9` is ("", 9). None without a
    number at the end."""
    m = re.fullmatch(r"(.*?)(\d+)", version)
    return (m.group(1), int(m.group(2))) if m else None


def formats_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, two snapshots of the on-disk formats
    (contract/formats.json), read as the data an older release wrote and a
    program that reads the files the server writes for it."""
    for d in (old, new):
        _formats_snapshot(d)
    out: list[Change] = []
    o_fmt, n_fmt = old["formats"], new["formats"]
    for name in sorted(set(o_fmt) | set(n_fmt)):
        if name not in n_fmt:
            out.append(Change("breaking", name, "format removed"))
            continue
        if name not in o_fmt:
            out.append(Change("additive", name, "format added"))
            continue
        o, n = o_fmt[name], n_fmt[name]
        if o["read_back"] and not n["read_back"]:
            out.append(Change("breaking", name, "no longer read back by the server"))
        elif n["read_back"] and not o["read_back"]:
            out.append(Change("additive", name, "now read back by the server"))
        if o["version"] == n["version"]:
            continue
        was, now = _step(o["version"]), _step(n["version"])
        if was is None or now is None or was[0] != now[0]:
            out.append(Change("breaking", name, f"version changed from {o['version']!r} to {n['version']!r}, "
                                                "which is not a step up"))
        elif now[1] < was[1]:
            out.append(Change("breaking", name, f"version lowered from {o['version']!r} to {n['version']!r}"))
        elif n["read_back"]:
            # The build migrates the older version on open; F1 opens each
            # release's data to hold that.
            out.append(Change("additive", name, f"version raised from {o['version']!r} to {n['version']!r}; "
                                                "the build opens the older version's data"))
        else:
            out.append(Change("breaking", name, f"version raised from {o['version']!r} to {n['version']!r}; "
                                                f"a program that reads {o['version']!r} may not read it"))
    o_rel, n_rel = old["releases"], new["releases"]
    for release in sorted(set(o_rel) | set(n_rel), key=lambda r: [int(p) if p.isdigit() else p
                                                                   for p in r.split(".")]):
        where = f"release {release}"
        if release not in n_rel:
            out.append(Change("breaking", where, "the tests no longer open the data this release wrote"))
            continue
        if release not in o_rel:
            out.append(Change("additive", where, "release added: the tests open its data"))
            continue
        for name in sorted(o_rel[release]):
            was, now = o_rel[release][name], n_rel[release].get(name)
            if now != was:
                out.append(Change("breaking", where, f"the {name} version it wrote changed from {was!r} to {now!r}"))
    return out


def _audit_snapshot(d) -> None:
    """Refuses `d` unless it has the shape tests/audit_contract.rs writes."""
    if not (isinstance(d, dict) and all(isinstance(d.get(k), list) and all(isinstance(v, str) for v in d[k])
                                        for k in ("members", "actions"))):
        raise ContractError("an audit snapshot has no `members` or `actions` list")


def audit_changes(old: dict, new: dict) -> list[Change]:
    """Every change from `old` to `new`, two snapshots of the audit records
    (contract/audit.json), read as a program that reads the logs of `old`:
    the members of a record, then the actions, each by name."""
    for d in (old, new):
        _audit_snapshot(d)
    out: list[Change] = []
    for part, label in (("members", "member"), ("actions", "action")):
        o, n = set(old[part]), set(new[part])
        for name in sorted(o | n):
            if name not in n:
                out.append(Change("breaking", f"{label} {name}", f"{label} removed"))
            elif name not in o:
                out.append(Change("additive", f"{label} {name}", f"{label} added"))
    return out


# The snapshots under contract/ that `--against` compares, each with its
# classifier, in the order it reports them.
SNAPSHOTS = (("cli", CLI_PATH, cli_changes), ("config", CONFIG_PATH, config_changes),
             ("mcp", MCP_PATH, mcp_changes), ("env", ENV_PATH, env_changes),
             ("formats", FORMATS_PATH, formats_changes), ("audit", AUDIT_PATH, audit_changes))


# Breaking changes a reviewed commit accepts against one release tag: a
# correction of the document to what the server already did. Each entry
# names the change as this script prints it, the tag, the reason, and its
# proof: a request the server refuses with the status and problem type
# given, which crates/vcon-server/src/api.rs
# (accepted_contract_changes_are_refusals) sends to a server.
ACCEPTED_PATH = "contract/accepted.json"
PROOF_KEYS = ("key", "method", "path", "status", "problem")
# An intended break of a release that breaks clients on purpose may be
# accepted without a proof, only in what the server answers: an entry with
# `"intended": "response"` names, in `change`, one place of a response
# body (`$...`) and the exact change there, such as `$.unchecked[]: closed
# enum gained ['url_fetch']`. It accepts that change in every response
# whose body has that place, which a schema shared by many responses
# gives, and nothing in a request: a request-side break still needs a
# proof. A body change is printed as `<METHOD> <path> <status> <media>
# $...`.
INTENDED = "response"
RESPONSE_BODY = re.compile(r"[A-Z]+ \S+ \d{3} \S+/\S+ (\$\S*)")


def _intended(e) -> tuple[str, str] | None:
    """(place, change) of an intended entry, or None for an entry with a
    proof; a ContractError for an intended entry of another form."""
    if "intended" not in e:
        return None
    if e.get("intended") != INTENDED or e.get("surface") != "openapi" or "proof" in e:
        raise ContractError(f"an intended change is an openapi response change with no proof: {e.get('change')!r}")
    place, sep, change = str(e.get("change", "")).partition(": ")
    if not sep or not place.startswith("$") or " " in place or not change:
        raise ContractError(f"an intended change names one place of a response body and the change there, "
                            f"as `$.member: what changed`: {e.get('change')!r}")
    return place, change


def _matches(e, intended, c: Change) -> bool:
    if c.kind != "breaking":
        return False
    if intended is None:
        return f"{c.kind} {c.path}: {c.message}" == e.get("change")
    body = RESPONSE_BODY.fullmatch(c.path)
    return body is not None and body.group(1) == intended[0] and c.message == intended[1]


def accept(label: str, changes: list[Change], entries: list, ref: str):
    """(changes with each listed breaking one made `accepted`, problems):
    a problem is an entry of this surface against another tag (stale once
    a newer release is the baseline) or one that matches no change."""
    problems = []
    out = list(changes)
    for e in entries:
        if not str(e.get("reason", "")).strip():
            raise ContractError(f"an accepted change has no reason: {e.get('change')!r}")
        intended = _intended(e)
        if intended is None:
            proof = e.get("proof")
            if not isinstance(proof, dict) or any(k not in proof for k in PROOF_KEYS):
                raise ContractError(
                    f"an accepted change has no proof with {', '.join(PROOF_KEYS)}: {e.get('change')!r}")
            if not (isinstance(proof["status"], int) and 400 <= proof["status"] < 500):
                raise ContractError(f"the proof of {e.get('change')!r} is no refusal: status {proof['status']!r}")
        if e.get("surface") != label:
            continue
        if e.get("against") != ref:
            problems.append(f"stale accepted change against {e.get('against')}, the baseline is {ref}: "
                            f"delete it from {ACCEPTED_PATH}: {e.get('change')}")
            continue
        matched = False
        for i, c in enumerate(out):
            if _matches(e, intended, c):
                out[i] = Change("accepted", c.path, c.message)
                matched = True
        if not matched:
            problems.append(f"{ACCEPTED_PATH} accepts a change that is not there: {e.get('change')}")
    return out, problems


def _accepted_entries(root) -> list:
    path = pathlib.Path(root) / ACCEPTED_PATH
    if not path.exists():
        return []
    entries = json.loads(path.read_text(encoding="utf-8")).get("entries")
    if not isinstance(entries, list):
        raise ContractError(f"{ACCEPTED_PATH} has no `entries` list")
    return entries


def _report_accepting(label: str, changes: list[Change], entries: list, ref: str) -> int:
    changes, problems = accept(label, changes, entries, ref)
    n = _report(label, changes)
    for p in problems:
        print(f"{label}: {p}")
    return n + len(problems)


def _report(label: str, changes: list[Change]) -> int:
    prefix = f"{label}: " if label else ""
    for c in changes:
        print(f"{prefix}{c.kind} {c.path}: {c.message}")
    n = sum(c.kind == "breaking" for c in changes)
    print(f"{prefix or 'contract_diff: '}{len(changes)} change(s), {n} breaking")
    return n


def against(ref: str, root, git, extra=()) -> int:
    """Compares the work tree at `root` with `ref`, each surface in turn,
    reading `ref` through `git(args) -> (code, stdout)`. `extra` are
    accepted entries beside those of ACCEPTED_PATH (scripts/contract_job.py
    passes the proofs a release being made moved out of it). Returns the
    exit status: 0, 1 or 2."""
    root = pathlib.Path(root)
    rc, _ = git(["rev-parse", "--verify", f"{ref}^{{commit}}"])
    if rc != 0:
        print(f"contract_diff: {ref!r} names no commit; nothing was decided", file=sys.stderr)
        return 2
    broken = 0
    try:
        entries = _accepted_entries(root) + list(extra)
        rc, text = git(["show", f"{ref}:{OPENAPI_PATH}"])
        if rc != 0:
            print(f"openapi: no baseline at {ref}")
        else:
            new = json.loads((root / OPENAPI_PATH).read_text(encoding="utf-8"))
            broken += _report_accepting("openapi", openapi_changes(json.loads(text), new), entries, ref)
        rc, text = git(["ls-tree", "--name-only", ref, "--", PROBLEMS_PATH + "/"])
        old_names = [line.rsplit("/", 1)[-1] for line in text.splitlines() if line]
        if rc != 0 or not old_names:
            print(f"problems: no baseline at {ref}")
        else:
            new_names = os.listdir(root / PROBLEMS_PATH)
            broken += _report_accepting(
                "problems", problem_changes(problem_slugs(old_names), problem_slugs(new_names)), entries, ref
            )
        for label, path, changes in SNAPSHOTS:
            rc, text = git(["show", f"{ref}:{path}"])
            if rc != 0:
                print(f"{label}: no baseline at {ref}")
            else:
                new = json.loads((root / path).read_text(encoding="utf-8"))
                broken += _report_accepting(label, changes(json.loads(text), new), entries, ref)
    except (OSError, ValueError, ContractError) as e:
        print(f"contract_diff: {e}; nothing was decided", file=sys.stderr)
        return 2
    return 1 if broken else 0


USAGE = ("usage: contract_diff.py --kind openapi OLD.json NEW.json\n"
         "       contract_diff.py --kind problems OLD_DIR NEW_DIR\n"
         "       contract_diff.py --kind cli OLD.json NEW.json\n"
         "       contract_diff.py --kind config OLD.json NEW.json\n"
         "       contract_diff.py --kind mcp OLD.json NEW.json\n"
         "       contract_diff.py --kind env OLD.json NEW.json\n"
         "       contract_diff.py --kind formats OLD.json NEW.json\n"
         "       contract_diff.py --kind audit OLD.json NEW.json\n"
         "       contract_diff.py --against REF")


KINDS = ("openapi", "problems", "cli", "config", "mcp", "env", "formats", "audit")
# The JSON kinds main reads from two files, each with its classifier.
JSON_KINDS = {"openapi": openapi_changes, "cli": cli_changes, "config": config_changes, "mcp": mcp_changes,
              "env": env_changes, "formats": formats_changes, "audit": audit_changes}


def parse(argv: list[str]):
    """("against", REF) or (KIND, OLD, NEW) for a usage main takes, else None."""
    if len(argv) == 2 and argv[0] == "--against":
        return ("against", argv[1])
    if len(argv) == 4 and argv[0] == "--kind" and argv[1] in KINDS:
        return tuple(argv[1:])
    return None


def main(argv: list[str]) -> int:
    args = parse(argv)
    if args is None:
        print(USAGE, file=sys.stderr)
        return 2
    if args[0] == "against":
        root = pathlib.Path(__file__).resolve().parent.parent
        return against(args[1], root, git_runner(root))
    try:
        if args[0] in JSON_KINDS:
            docs = []
            for path in argv[2:]:
                with open(path, encoding="utf-8") as f:
                    docs.append(json.load(f))
            changes = JSON_KINDS[args[0]](*docs)
        else:
            changes = problem_changes(problem_slugs(os.listdir(argv[2])), problem_slugs(os.listdir(argv[3])))
    except (OSError, ValueError, ContractError) as e:
        print(f"contract_diff: {e}; nothing was decided", file=sys.stderr)
        return 2
    return 1 if _report("", changes) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
