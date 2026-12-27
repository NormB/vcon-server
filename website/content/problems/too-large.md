+++
title = "too-large"
template = "problem.html"
[extra]
status = 413
problem_title = "The body is over the size limit"
+++

## When

The body is longer than `limits.body`, checked against `Content-Length` before anything is read and again as it arrives; or its gzip layers, together, inflate past `limits.inflated`.

Since 0.7.4 also: the JSON has so many small values that it would take more than 64 MiB of memory, beside its text. The answer's `detail` says so. See [fixed limits](@/docs/configuration.md#fixed-limits).

A message to `POST /mcp` gets it too when it would take more memory than its tenant may ever hold, which is half of [`limits.body_memory`](@/docs/configuration.md#the-bodies-held-at-once), or one of the largest requests when that is more. The `detail` says so.

## What to do

Send long recordings by URL rather than inline, or raise the limit. See [configuration](@/docs/configuration.md#where-the-defaults-come-from).

A vCon that is too large as a message to `POST /mcp` may still be stored with `POST /vcons`.

The limit on the values is fixed. A vCon past it has a list of a million numbers or more, or some 75,000 words each with its own times. Put such a list into a file and name it by its URL, or put it into a `body` as text.
