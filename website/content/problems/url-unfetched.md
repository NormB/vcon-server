+++
title = "url-unfetched"
template = "problem.html"
[extra]
status = 422
problem_title = "A file the vCon refers to could not be fetched"
+++

## When

The tenant's setting `url_fetch` is `require`, and a file the vCon being stored refers to by `url`, in a dialog, an attachment, an analysis, or the link to a prior vCon, was not fetched. The answer's `pointer` names that `url` member, such as `/dialog/0/url`, and its `detail` says why:

- the vCon refers to more files than the server's `url_fetch.max_files`;
- the `url` is not an `https` URL with a host;
- its host is not in the server's `url_fetch.hosts` (with none listed, no file is fetched);
- its host is, or resolves to, an address that is not public;
- its host has no address;
- a redirect went to another host, port or scheme, or there were more than five;
- the answer's status was not 200;
- the file is larger than `url_fetch.max_bytes`;
- the fetch took longer than `url_fetch.timeout_seconds`;
- the connection, TLS or HTTP failed.

The URL itself is not repeated in the answer or the log, since it may hold a token. A file that was fetched and breaks a rule of the draft, such as a `content_hash` that is not its hash, is refused with that rule's problem instead; see [files at a url](@/docs/storing-vcons.md#files-at-a-url). Nothing is stored, and the refusal is recorded in the audit log.

## What to do

Put the file where the server may fetch it: on an HTTPS host that the server's operator lists in [`url_fetch.hosts`](@/docs/configuration.md#files-at-a-url), answering 200 within the limits, and send the vCon again. To store vCons whose files the server does not fetch, ask the tenant's administrator to set `url_fetch` to `off`; see [administer a tenant with a key](@/docs/tenant-administration.md).
