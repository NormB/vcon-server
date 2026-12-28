+++
title = "no-session"
template = "problem.html"
[extra]
status = 401
problem_title = "A live session is needed"
areas = ["access"]
+++

## What happened {#when}

`GET /session` and `POST /session/logout` are for a browser in which somebody has
signed in. The request had no cookie of such a session, or its session has ended.
This release has no way to sign in yet, so every request to these two addresses
gets an error.

```sh
curl -sS "$URL/session" | jq .
```

```text
{
  "status": 401,
  "title": "A live session is needed",
  "type": "https://vcon-server.com/problems/no-session"
}
```

## What to do {#what-to-do}

**In a script,** do not use these two addresses. They take no key. To ask who a
key belongs to and what it may do, use `GET /key`:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY" | jq -c .scopes
```

```text
["write","read","delete","legal","audit","tenant_admin"]
```

**In a browser,** sign in again, once a release offers it. A session ends 15
minutes after its last use and 8 hours after its start; a [tenant](@/docs/glossary.md#tenant) can set less. It
also ends when the user signs out, when the roles of the user or the [role cap](@/docs/glossary.md#role) of
the tenant change, when the user is deactivated and when the tenant is removed. The
answer is the same for all of these, so that a stranger learns nothing from it.

## Can I send the request again?

It does no harm, and does not help without a new session. Each refusal is counted
in the audit log.

## Related

- [Sessions](@/docs/session-origin.md)
- [What is built](@/docs/status.md)
