+++
title = "Problem types"
description = "Every refusal vcon-server answers with, as an RFC 9457 problem document whose type is one of these pages."
sort_by = "title"
template = "problems.html"
page_template = "problem.html"
+++

Every refusal is an `application/problem+json` document with `type`, `title`
and `status`:

```json
{
  "type": "https://vcon-server.com/problems/conflict",
  "title": "Another vCon holds the uuid",
  "status": 409
}
```

Act on `type` (or `status`), never on `title`'s wording. No problem repeats
any part of the request, so a problem can be logged anywhere.

A vCon that breaks a rule of the draft it is written to is refused with the
rule named, and the place:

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

`rule` is the section of the draft and a word, `draft` the Internet-Draft
the vCon's `vcon` member names, `pointer` a JSON Pointer (RFC 6901) to the
member that is wrong or missing, and `detail` what the rule requires. The
pointer holds member names the draft defines and array indices, and nothing
the vCon's writer chose.
