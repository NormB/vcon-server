+++
title = "Problem types"
description = "The types of the RFC 9457 problem documents vcon-server refuses requests with, one page each."
sort_by = "title"
template = "problems.html"
page_template = "problem.html"
+++

Every refusal of the HTTP API is an `application/problem+json` document
with `type`, `title` and `status`:

```json
{
  "type": "https://vcon-server.com/problems/conflict",
  "title": "Another vCon holds the uuid",
  "status": 409
}
```

Act on `type` (or `status`), never on `title`'s wording. No problem repeats
any part of the request, so a problem can be logged anywhere.

Since 0.6.1 that includes a path no route serves
([`no-route`](@/problems/no-route.md)), a method a route does not take
([`method-not-allowed`](@/problems/method-not-allowed.md)) and
`POST /vcons/search` while search is off; 0.6.0 answers those with a
status and no body. Two answers are not problem documents: the refusals of
the MCP transport itself at `POST /mcp` (a body that is not one JSON-RPC
message, an `Origin` header, an `Accept` or `Content-Type` it does not
take, its own failure), and `429` with no body from the console's report route past its
rate. Over MCP, a refused tool call carries the problem document as the
`data` of its JSON-RPC error, or as the result of the call.

A vCon that breaks a rule of the draft it is written to is refused with the
rule named, and the place (except for a missing or malformed `uuid`, a
missing `created_at`, a malformed `critical` and an unsupported extension,
which keep the problem types they had before every rule was checked):

```json
{
  "type": "https://vcon-server.com/problems/bad-event",
  "title": "An event is not well formed",
  "status": 422,
  "rule": "4.3.8-button",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/events/0/button",
  "detail": "button is present in a keydown or keyup event, and absent from every other event. Stricter reading: an event of an extension's type included."
}
```

`rule` is the section of the draft and a short hyphenated name, `draft` the Internet-Draft
the vCon's `vcon` member names, `pointer` a JSON Pointer (RFC 6901) to the
member that is wrong or missing, and `detail` what the rule requires. The
pointer holds member names the draft defines and array indices, and nothing
the vCon's writer chose.
