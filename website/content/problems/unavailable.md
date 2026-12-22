+++
title = "unavailable"
template = "problem.html"
[extra]
status = 503
problem_title = "The service cannot answer now"
+++

## When

The server cannot read what the request needs right now, such as the key table; or the key's tenant is being removed. Since 0.6.3 it is also the answer when other work held the tenant's catalog for the 30 seconds a request waits for it. Nothing was stored or changed then.

## What to do

If the answer has a `Retry-After` header, send the request again after that many seconds. Otherwise retry with backoff. If its tenant was being removed, the key will soon answer `unauthorized`.
