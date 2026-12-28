+++
title = "unknown-key"
template = "problem.html"
[extra]
status = 404
problem_title = "No key has the id"
areas = ["admin"]
needs = "a key of the tenant with the label <code>old laptop</code>"
before = '''
curl -sS -f -o /dev/null "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d '{"label": "old laptop", "scopes": ["read"]}'
'''
+++

## What happened {#when}

Somebody wanted to revoke a key, so that it stops working, and there is no key with this id.
**So the key that you mean may still work.**

```sh
curl -sS -X DELETE "$URL/tenant/keys/0000000000000000" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 404,
  "title": "No key has the id",
  "type": "https://vcon-server.com/problems/unknown-key"
}
```

## Check these, in this order {#what-to-do}

### 1. It is not the id

The address needs the id of the key, 16 characters, and not its label or the key itself. This
finds the id for a label:

```sh
ID=$(curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $KEY" | jq -r '.[] | select(.label == "old laptop") | .id')
echo "$ID"
```

```text
<id of the key>
```

If you have the key itself and not its label, ask with it: `GET /key` prints its id.

### 2. It belongs to another tenant

At `/tenant/keys/` you reach only the keys of your own [tenant](@/docs/glossary.md#tenant). The operator reaches all of them,
at `/admin/keys/{id}`.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/tenant/keys/$ID" -H "Authorization: Bearer $KEY"
```

```text
204
```

The key does not work any more.

## Can I send the request again?

Yes, with the right id.

## Related

- [List and revoke the tenant's keys](@/docs/tenant-administration.md#list-and-revoke-the-tenant-s-keys)
- [`unknown-tenant`](@/problems/unknown-tenant.md)
