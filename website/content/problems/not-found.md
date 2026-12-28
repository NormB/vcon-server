+++
title = "not-found"
template = "problem.html"
[extra]
status = 404
problem_title = "No vCon has the uuid"
areas = ["read", "erase"]
+++

## What happened {#when}

Your [tenant](@/docs/glossary.md#tenant) has no [vCon](@/docs/glossary.md#vcon) with this uuid, and never had one. For a deleted vCon the
answer is [`gone`](@/problems/gone.md) instead.

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2cff" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 404,
  "title": "No vCon has the uuid",
  "type": "https://vcon-server.com/problems/not-found"
}
```

A request for a consent record gets this answer too, when the vCon is there and has
no record.

## Check these, in this order {#what-to-do}

### 1. The key belongs to another tenant

A key sees only the vCons of its own tenant, and is never told that another tenant
has the uuid. This prints the tenant of the key:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY" | jq -r .tenant
```

```text
<tenant id>
```

### 2. The uuid is not the one you think

Compare it with a vCon that is there. This prints the newest one; a larger `limit`
shows more:

```sh
curl -sS "$URL/vcons?limit=1" -H "Authorization: Bearer $KEY" | jq -r '.vcons[] | "\(.uuid) \(.stored_at)"'
```

```text
<uuid> <time>
```

### 3. It was never stored

The program that should have stored it got an error, or is still waiting to send.
Look into its log. The audit log has every attempt that reached the server. This
prints the last one that was refused, with a key that has the [scope](@/docs/glossary.md#scope) `audit`:

```sh
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $KEY" \
  | jq -c 'select(.action == "create" and .status >= 400) | {at, status, target}' | tail -n 1
```

```text
{"at":"<time>","status":<status>,"target":<uuid or null>}
```

`target` is the uuid, or `null` if the server refused the request before it read one.

## Can I send the request again?

Yes. Reading changes nothing.

## Related

- [Audit logs](@/docs/audit-logs.md)
- [`bad-path-uuid`](@/problems/bad-path-uuid.md)
