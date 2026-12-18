+++
title = "unsupported-media-type"
template = "problem.html"
[extra]
status = 415
problem_title = "This media type is not taken"
+++

## When

On a route that takes a vCon (`POST /vcons`, `PUT /vcons/{uuid}`), the `Content-Type` is not `application/vcon`, `application/vcon+gzip` or `application/json` (any case, any parameters), and not absent. `POST /vcons/search` takes `application/json` alone, and refuses a request with none. The console's report route takes `application/csp-report` or `application/reports+json`.

## What to do

Send one of the media types the route takes.
