+++
title = "not-a-vcon"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is not a vCon this server can read"
areas = ["content"]
no_example = "This page has no example. No request brings this answer in the present release: each fault that the server knows has a page of its own."
+++

## What happened {#when}

The part of the server that reads [vCons](@/docs/glossary.md#vcon) refused what you sent, for a reason that the server
has no name for. Nothing was stored.

In the present release every reason has a name. This one is there for the time after an
update, if the reader finds a new kind of fault before the server knows it.

## What to do {#what-to-do}

1. Check the file with [`vcon-client check`](@/docs/vcon-client.md). It uses the same rules
   and needs no server.
2. Compare the file with [what is checked](@/docs/storing-vcons.md#what-is-checked).
3. If you find nothing, [report it](https://github.com/NormB/vcon-server/issues) with the
   release of the server. Do not send the vCon itself: it has personal data in it.

## Can I send the request again?

With the same file the answer stays the same.

## Related

- [`no-form`](@/problems/no-form.md), [`not-json`](@/problems/not-json.md): the usual
  answers for something that is not a vCon.
