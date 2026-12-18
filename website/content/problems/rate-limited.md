+++
title = "rate-limited"
template = "problem.html"
[extra]
status = 429
problem_title = "Too many requests from this key or tenant"
+++

## When

A request was refused before it ran, for one of these reasons:

- The key has used its rate, [`limits.rate.key`](@/docs/configuration.md) (none unless configured). The problem's `limit` member is `"key"`.
- The keys and sessions of its tenant together have used the tenant's rate, `limits.rate.tenant` or the tenant's own (see [tenant limits](@/docs/tenant-limits.md)). The problem's `limit` member is `"tenant"`.
- An MCP tool call came from a key that has already made `mcp.calls_per_second` calls in the current one-second window (100 unless configured). This refusal is a JSON-RPC error that carries this problem as its data.

In each case the request did not run; an HTTP request's body was not read. `retry_after_ms` says how long until a request would be taken. An HTTP answer also carries `Retry-After`, in whole seconds and at least 1. Refusals of this kind are counted in the audit log, one record a minute for each key (`rate_limited`, or the tool's action for MCP), not one record for each refusal.

## What to do

Wait `retry_after_ms` milliseconds, or the `Retry-After` seconds, and send again, or send fewer requests a second. When the tenant's limit refused the request, the tenant's other keys or sessions are sending too. The rates in force are in the server's configuration, `[limits.rate]`, or set for the tenant by an operator; a tenant's administrator reads them at `GET /tenant/usage`.
