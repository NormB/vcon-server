+++
title = "gone"
template = "problem.html"
[extra]
status = 410
problem_title = "The vCon was deleted or purged"
areas = ["read", "store", "erase"]
+++

## What happened {#when}

There was a [vCon](@/docs/glossary.md#vcon) with this uuid, and it was deleted or has reached the end of its
time. The server keeps the uuid, so the same vCon cannot come back by accident: it
is not read, not stored again and not replaced.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c14
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
curl -sS -X DELETE "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY"
curl -sS "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 410,
  "title": "The vCon was deleted or purged",
  "type": "https://vcon-server.com/problems/gone"
}
```

## What to do {#what-to-do}

**If it was meant,** there is nothing to do. A program that sends vCons should
take this answer as final and not try again.

**If it was a mistake,** a deleted vCon can be brought back until it is [purged](@/docs/glossary.md#purge),
which is when the server erases it for good. This needs a key with the [scope](@/docs/glossary.md#scope)
`legal`.

1. Is it still there? The header `Vcon-State` says so:

   ```sh
   curl -sS -o /dev/null -D - "$URL/legal/vcons/$UUID" -H "Authorization: Bearer $KEY" | grep -i '^vcon-state'
   ```

   ```text
   vcon-state: deleted
   ```

   If this prints nothing, the answer was `410` again: the vCon is purged. It is
   then only in a backup, if there is one.

2. Bring it back:

   ```sh
   curl -sS -o /dev/null -w '%{http_code}\n' -X POST "$URL/legal/vcons/$UUID/restore" -H "Authorization: Bearer $KEY"
   ```

   ```text
   200
   ```

**If you want to store a changed vCon,** give it a new uuid.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY"
```

```text
200
```

## Can I send the request again?

It does no harm, and the answer stays the same until somebody restores the vCon.

## Related

- [Retention and legal holds](@/docs/retention-and-holds.md): how long a deleted
  vCon is kept.
- [`not-found`](@/problems/not-found.md)
