+++
title = "bad-query"
template = "problem.html"
[extra]
status = 400
problem_title = "The query is not one this route takes"
+++

## When

A query the route does not take:

- `DELETE /admin/tenants/{id}` with a query other than `force=true` or
  `force=false`;
- `GET /vcons`, `GET /audit` or `GET /admin/audit` with a parameter the
  route does not name, a parameter given twice, or a value it cannot read;
- `GET /vcons` or a search with the `next` of a list that
  [ended early](@/docs/http-api.md#reading-under-consent), made before the
  tenant's key was rotated (since 0.7.4): begin again without `cursor`;
- a read of a vCon (`GET /vcons/{uuid}`, `GET /legal/vcons/{uuid}`,
  `GET /legal/vcons/{uuid}/versions/{version}`) whose `reveal` parameter is
  not the only parameter, is given twice, or names no part;
- a read of a vCon whose `view` is not `masked`, is given twice, or is
  sent with `reveal`;
- `GET /audit/checkpoints` or `GET /admin/audit/checkpoints` with a
  parameter other than `after`, or an `after` that is not a whole number;
  `GET /audit/checkpoint-keys` or `GET /admin/audit/checkpoint-keys` with
  any query;
- `POST /vcons/search` (or the MCP tool `vcon_search`) whose body is not
  one JSON object of the search's members, with values it can read.

## What to do

Send no query, or one the route's row on the
[HTTP API](@/docs/http-api.md) page names. For `reveal`, send it alone,
once, with one of `parties`, `subject`, `dialog`, `analysis`, `links`,
`all` or `audio`.
