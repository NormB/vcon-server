+++
title = "forbidden"
template = "problem.html"
[extra]
status = 403
problem_title = "The key does not allow this"
+++

## When

The key is valid but lacks the route's scope: `write`, `read`, `delete`, `legal` or `audit` for a tenant's vCon and audit routes, `tenant_admin` for `/tenant/…`, `admin` for the admin routes, `metrics` for `/metrics`. A tenant key never reaches the admin routes, and an operator key never reaches a tenant's vCons. An operator key cannot be asked for over HTTP: a request for one names `admin` or `metrics` and is answered [`bad-scopes`](@/problems/bad-scopes.md). Over MCP, a tool call is refused the same way when the key lacks the tool's scope.

## What to do

Use a key with the scope the route needs. See [tenants and keys](@/docs/tenants-and-keys.md).
