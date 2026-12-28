+++
title = "bad-expiry"
template = "problem.html"
[extra]
status = 422
problem_title = "A key cannot have this expiry"
areas = ["admin"]
+++

## What happened {#when}

Somebody asked for a new key and said how long it should be valid. That time is not possible. No
key was made.

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"label": "reports", "scopes": ["read"], "expires_in_days": 400}' | jq .
```

```text
{
  "status": 422,
  "title": "A key cannot have this expiry",
  "type": "https://vcon-server.com/problems/bad-expiry"
}
```

## What to do {#what-to-do}

Use one of these:

| You want | Send |
|---|---|
| 90 days | nothing about the time |
| another time | `"expires_in_days"` with a number from 1 to 365 |
| a key that does not expire | `"no_expiry": true`, and no `expires_in_days` |

If `"no_expiry": true` alone gets this answer, the operator does not allow such keys on this
server (`keys.no_expiry = false`). Then 365 days is the longest time.

## How to see that it is repaired

The key is made. The answer has it in the member `token`, this once and never again. Here only
is printed whether it expires:

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"label": "reports", "scopes": ["read"], "expires_in_days": 365}' | jq '.expires_at != null'
```

```text
true
```

## Can I send the request again?

Yes, with another time.

## Related

- [Set a key's expiry](@/docs/tenant-administration.md#set-a-key-s-expiry-and-see-when-it-was-last-used)
- [`unauthorized`](@/problems/unauthorized.md): what a key gets that has expired.
