+++
title = "forbidden"
template = "problem.html"
[extra]
status = 403
problem_title = "The key does not allow this"
areas = ["access"]
+++

## What happened {#when}

The key is good, and it was not made for this kind of request. A key has one or
more [scopes](@/docs/glossary.md#scope). A scope is a permission, such as `read` or `write`. Nothing was read
or changed.

Here a key that may only read tries to store:

```sh
READER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label only-reads --config $CONFIG | jq -r .token)
VCON='{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c10", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
curl -sS "$URL/vcons" -H "Authorization: Bearer $READER" -H "Content-Type: application/vcon" -d "$VCON" | jq .
```

```text
{
  "detail": "This needs a tenant's key with the scope write.",
  "status": 403,
  "title": "The key does not allow this",
  "type": "https://vcon-server.com/problems/forbidden"
}
```

## Check these, in this order {#what-to-do}

### 1. The key lacks the scope

`detail` names the scope that the request needs. Ask the server which ones the key has:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $READER" | jq -c '{scopes, tenant}'
```

```text
{"scopes":["read"],"tenant":"<tenant id>"}
```

This is what each request needs:

| Request | Scope |
|---|---|
| Store or replace a vCon, set a consent record | `write` |
| Read, list, search | `read` |
| Delete a vCon, erase a party | `delete` |
| Everything under `/legal/` | `legal` |
| `GET /audit` | `audit` |
| Everything under `/tenant/` | `tenant_admin` |
| Everything under `/admin/` | `admin` |
| `GET /metrics` | `metrics` |

The scopes of a key cannot be changed. Make a new key that has the one you need:

```sh
WRITER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --label may-store --config $CONFIG | jq -r .token)
```

### 2. It is the wrong kind of key

`detail` then says that the key of a tenant or of an operator is needed. If `tenant` is
`null` in the answer of `GET /key`, it is the key of an operator.
It manages [tenants](@/docs/glossary.md#tenant) and never reaches a [vCon](@/docs/glossary.md#vcon). The other way round, a key of a
tenant never reaches `/admin/`:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $OPS" | jq -c '{scopes, tenant}'
```

```text
{"scopes":["admin"],"tenant":null}
```

## How to see that it is repaired

The same request with the new key is taken. `201` means stored, and `200` that it
was there already:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" -d "$VCON"
```

```text
201
```

## Can I send the request again?

Yes, with another key. With the same key the answer stays the same. Each refusal
is in the audit log.

## Related

- [Roles and scopes](@/docs/roles-and-scopes.md)
- [`wrong-listener`](@/problems/wrong-listener.md): the key is right and the port
  is not.
