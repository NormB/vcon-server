+++
title = "search-limited"
template = "problem.html"
[extra]
status = 429
problem_title = "Too many searches from this key or tenant"
+++

## When

A search (`POST /vcons/search` or the MCP tool `vcon_search`) came from a key that has already made `search.per_key_per_minute` searches in the current one-minute window (6 unless configured), or from a tenant whose keys have made `search.per_tenant_per_minute` (30 unless configured). The search did not run. Over HTTP, the answer's `Retry-After` header says how many seconds remain in the window; over MCP the tool's error result carries the problem alone. The first refusal of a key's window is recorded in the tenant's audit log as `search` with status 429; the rest of that window are counted, one record a minute.

## What to do

Wait the `Retry-After` seconds (over MCP, until the minute's window ends) and search again, or search less often. A wider window or a larger `scan` in one search reads more vCons per call.
