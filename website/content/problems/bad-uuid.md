+++
title = "bad-uuid"
template = "problem.html"
[extra]
status = 422
problem_title = "The uuid is not in RFC 9562 text form"
+++

## When

The vCon's `uuid` is not a string in RFC 9562 text form. Or the `uuid` in the `unprotected` object of an encrypted vCon is neither that form nor its 32 hexadecimal digits without hyphens: a braced uuid, a `urn:uuid:` URN, or any other text.

## What to do

Write the uuid as 36 characters with hyphens. The `unprotected.uuid` of an encrypted vCon may also be written without its hyphens, in either case of its letters; see [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).
