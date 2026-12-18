+++
title = "no-route"
template = "problem.html"
[extra]
status = 404
problem_title = "No route serves the path"
+++

## When

Since 0.6.1. The request's path is not one the server serves: no route has it, a parameter of the path (a uuid, a version or an id) is not UTF-8 once its `%` escapes are decoded, a path under `/console/` names no file of the console, or `POST /vcons/search` came from a key that may search while search is off (`search.enabled` is `false`). A path no route has is answered before any key is read. Nothing is recorded in the audit log. Release 0.6.0 and earlier answer the same requests 404 with no body, and a parameter that is not UTF-8 400 in plain text.

## What to do

Check the path against the [HTTP API](@/docs/http-api.md) page; a client file's `url` holds the server's address with no path. For search, ask the server's operator to turn it on ([search vCon text](@/docs/search-text.md)).
