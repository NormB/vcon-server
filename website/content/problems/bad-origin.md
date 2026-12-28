+++
title = "bad-origin"
template = "problem.html"
[extra]
status = 403
problem_title = "The request does not come from this listener's own pages"
areas = ["access"]
+++

## What happened {#when}

A request with the cookie of a browser session must come from a web page of the
server itself. This one did not show that it does, or the server was never told
its own web address. This protects a signed-in user from the pages of others.

```sh
COOKIE=__Host-vcs_session=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
curl -sS "$URL/session" -H "Cookie: $COOKIE" -H 'Sec-Fetch-Site: same-origin' | jq .
```

```text
{
  "status": 403,
  "title": "The request does not come from this listener's own pages",
  "type": "https://vcon-server.com/problems/bad-origin"
}
```

## Check these, in this order {#what-to-do}

### 1. The request comes from a script

A script uses a key, not a session. Send `Authorization: Bearer ...` and no cookie.

### 2. The server does not know its own web address

```sh
sudo grep public_origin $CONFIG || echo "not set"
```

```text
not set
```

Then every request with a session is refused. Set `public_origin` to what the
address bar of the browser shows, and restart the server.
[Set a listener's public origin](@/docs/session-origin.md#steps) shows each step.

### 3. The address is set and is not the same

Scheme, host and port must be equal, in lower case, without a path and without a
`/` at the end. Leave out port 443. `https://vcon.example.com` and
`https://vcon.example.com:8443` are two different addresses.

### 4. A proxy changes the headers

A proxy in front of the server has to pass on `Origin` and `Sec-Fetch-Site` as the
browser sent them.

## How to see that it is repaired

The same request gets another answer:
[`no-session`](@/problems/no-session.md), because this cookie belongs to no
session.

## Can I send the request again?

Yes. The server did not look at the session, and nothing was changed.

## Related

- [Sessions](@/docs/session-origin.md)
- [`bad-csrf`](@/problems/bad-csrf.md)
