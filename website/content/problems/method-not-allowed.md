+++
title = "method-not-allowed"
template = "problem.html"
[extra]
status = 405
problem_title = "The route does not take the method"
+++

## When

Since 0.6.1. A route has the request's path, and does not take its method, such as `DELETE /key` or `GET /mcp`. The answer's `Allow` header lists the methods the route takes. It is answered before any key is read, and nothing is recorded in the audit log. Release 0.6.0 and earlier answer the same requests 405, with `Allow`, and no body.

## What to do

Send one of the methods `Allow` lists; the [HTTP API](@/docs/http-api.md) page has each route's methods.
