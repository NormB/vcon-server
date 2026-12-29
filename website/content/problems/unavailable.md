+++
title = "unavailable"
template = "problem.html"
[extra]
status = 503
problem_title = "The service cannot answer now"
areas = ["access", "server"]
needs = "a server with little room for requests, <code>limits.body = 1000000</code> and <code>limits.body_memory = 2000000</code>, while another program is sending"
before = '''
try_with '\n[limits]\nbody = 1000000\nbody_memory = 2000000\n'
{ head -c 999990 /dev/zero; sleep 12; } | curl -sS -o /dev/null -X POST "$URL/vcons" -H "Authorization: Bearer $KEY" --upload-file - &
sleep 4
'''
after = '''
wait
put_back
'''
+++

## What happened {#when}

The server is running, and right now it cannot do what the request needs. It did not
do a part of it. In most cases it works a few seconds later.

```sh
VCON='{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c22", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$VCON" | jq .
```

```text
{
  "detail": "The server holds as many bytes of bodies as it has room for, in all or for this tenant. The same request can be sent again.",
  "status": 503,
  "title": "The service cannot answer now",
  "type": "https://vcon-server.com/problems/unavailable"
}
```

## Check these, in this order {#what-to-do}

### 1. It passes by itself

If the answer has a header `Retry-After`, wait that many seconds. If not, wait one
second, then two, then four. `curl` does both:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --retry 6 "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$VCON"
```

```text
201
```

### 2. The answer has a `detail` about bytes, and it comes often

Many large requests come at the same time. The operator can give more memory for them
with [`limits.body_memory`](@/docs/configuration.md#the-bodies-held-at-once).

### 3. There is no `detail`, and it does not pass

Ask the server about itself, with any good key:

```sh
curl -sS "$URL/health" -H "Authorization: Bearer $KEY"
```

```text
{"status":"ok"}
```

- **`/health` is `ok`:** another program held the [catalog](@/docs/glossary.md#catalog) of your [tenant](@/docs/glossary.md#tenant) for more than
  30 seconds. A catalog is the database of a tenant. The log of the server names what
  held it: see [who holds a catalog](@/docs/operations.md#who-holds-a-catalog).
- **`/health` gives the same error:** the server cannot read its own database, or your
  tenant is being removed. The operator looks into the log and at the disk:

  ```sh
  sudo journalctl -u vcon-server -p warning --since -10min -o cat | tail -n 20
  df -h --output=pcent /var/lib/vcon-server
  ```

  ```text
  …
  ```

  When the tenant is gone, the key gets [`unauthorized`](@/problems/unauthorized.md).

### 4. It was the erasure of a party

Since 0.7.5 a tenant can have only [some of them](@/docs/configuration.md#fixed-limits)
running at once. Wait until the others have ended.

### 5. The `detail` names the lock on the catalog database

The server keeps its data in PostgreSQL, and its connection there ended, as in a
restart of the database. It serves again by itself, except after a key rotation: then
the operator starts it again. If that takes more than a minute, a
command of the operator is at work on the database, or `migrate` has changed it: see
[commands beside a server, and alone](@/docs/postgres-catalog.md#commands-beside-a-server-and-alone).

## Can I send the request again?

Yes. Nothing was stored, changed or erased. A refused read or erasure is in the audit
log with the status 503, but not one that the lock refused: then nothing can be written.

## Related

- [Operations](@/docs/operations.md)
- [`audit-failed`](@/problems/audit-failed.md)
- [`internal`](@/problems/internal.md)
