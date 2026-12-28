+++
title = "key-and-session"
template = "problem.html"
[extra]
status = 400
problem_title = "The request carries both a key and a session cookie"
areas = ["access"]
+++

## What happened {#when}

The request had two proofs of who sends it: a key in the header `Authorization`,
and the cookie of a browser session. The server takes one of them, and does not
choose. Nothing was read or changed.

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY" -H "Cookie: __Host-vcs_session=x" | jq .
```

```text
{
  "status": 400,
  "title": "The request carries both a key and a session cookie",
  "type": "https://vcon-server.com/problems/key-and-session"
}
```

## What to do {#what-to-do}

- **In a script or a program:** send the key and no cookie. The usual cause is an
  HTTP client that keeps cookies of the same host, for example `curl` with
  `--cookie` or a client that shares the cookies of a browser. Turn that off.
- **In a web page:** the browser sends the cookie by itself. Do not add an
  `Authorization` header.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $KEY"
```

```text
200
```

## Can I send the request again?

Yes, with one of the two. Each refusal is counted in the audit log of the
operators.

## Related

- [Sessions](@/docs/session-origin.md)
- [`unauthorized`](@/problems/unauthorized.md)
