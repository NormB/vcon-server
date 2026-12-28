+++
title = "unknown-tenant"
template = "problem.html"
[extra]
status = 404
problem_title = "No tenant has the id"
areas = ["admin"]
+++

## What happened {#when}

The address names a [tenant](@/docs/glossary.md#tenant), a customer or a department with keys of its own, and there is none
with this id.

```sh
curl -sS "$URL/admin/tenants/acme/keys" -H "Authorization: Bearer $OPS" | jq .
```

```text
{
  "status": 404,
  "title": "No tenant has the id",
  "type": "https://vcon-server.com/problems/unknown-tenant"
}
```

## What to do {#what-to-do}

The address needs the id, 32 characters of `0` to `9` and `a` to `f`, and not the name. This
finds the id for a name:

```sh
TENANT=$(curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" | jq -r '.[] | select(.name == "acme") | .id')
echo "$TENANT"
```

```text
<id of the tenant>
```

If nothing is printed, there is no such tenant on this server. Look whether `URL` names the right
one. If somebody removed the tenant, its id does not come back: a new tenant with the same name
has a new id.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants/$TENANT/keys" -H "Authorization: Bearer $OPS"
```

```text
200
```

## Can I send the request again?

Yes, with the right id.

## Related

- [`unknown-key`](@/problems/unknown-key.md): the same for a key.
- [Tenants and keys](@/docs/tenants-and-keys.md)
