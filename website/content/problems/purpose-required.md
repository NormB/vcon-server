+++
title = "purpose-required"
template = "problem.html"
[extra]
status = 400
problem_title = "The Purpose header is missing, or is not one token"
+++

## When

A `GET /vcons/{uuid}` came without a `Purpose` header and the tenant requires consent (its setting `consent_required` is on), or came with a `Purpose` header that is not one token: 1 to 64 characters of `a` to `z`, `0` to `9`, `_`, `.` and `-`, sent once. A header that cannot be a purpose is refused whether or not the tenant requires consent. Since 0.7.3 `GET /vcons` and `POST /vcons/search` are refused the same way. The MCP tools `vcon_get`, `vcon_list` and `vcon_search` answer the same for a missing `purpose` argument, or one that is not one token. The console and the terminal UI ask for a purpose when they get this answer.

## What to do

Send `Purpose: <token>` with the reason for the read, the list or the search, one of the purposes in the vCons' consent records. For a list or a search of a tenant that requires consent, the answer's `purposes` names those that the tenant's newest consent records in force list, at most 64, and `detail` says where the purpose goes.
