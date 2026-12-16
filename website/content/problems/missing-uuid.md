+++
title = "missing-uuid"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon has no uuid"
+++

## When

The unsigned vCon, or the vCon inside a signed one, has no `uuid`. Or an encrypted vCon has no `uuid` in its `unprotected` object: the server cannot decrypt the vCon to find its uuid, and has nothing else to file it by. A `uuid` member beside `ciphertext` does not count.

## What to do

Every vCon carries its uuid. In an encrypted vCon, write it in `unprotected`, as section 6.3.1 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) lays it out; the draft says it SHOULD be provided, and vcon-server requires it. See [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).
