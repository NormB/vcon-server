+++
title = "name-taken"
template = "problem.html"
[extra]
status = 409
problem_title = "Another tenant has the name"
areas = ["admin"]
+++

## What happened {#when}

A [tenant](@/docs/glossary.md#tenant) is one customer or one department, with keys and [vCons](@/docs/glossary.md#vcon) of its own. The operator wanted
to make one, and there is one with this name. Nothing was made.

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"name": "acme"}' | jq .
```

```text
{
  "status": 409,
  "title": "Another tenant has the name",
  "type": "https://vcon-server.com/problems/name-taken"
}
```

## What to do {#what-to-do}

First look whether it is the one that you want. If a script sent the request twice, the first one
made it:

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" | jq -r '.[] | select(.name == "acme") | .id'
```

```text
<id of the tenant>
```

- **It is the one:** use this id, and go on with
  [a key for it](@/docs/second-tenant.md#give-it-a-key).
- **It is another one:** choose another name.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants" -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"name": "acme-support"}'
```

```text
201
```

## Can I send the request again?

Not with this name.

## Related

- [A second tenant](@/docs/second-tenant.md)
- [`conflict`](@/problems/conflict.md): there is another vCon with this uuid.
