+++
title = "bad-scopes"
template = "problem.html"
[extra]
status = 422
problem_title = "A tenant key cannot hold these scopes"
areas = ["admin"]
+++

## What happened {#when}

Somebody asked for a new key. A [scope](@/docs/glossary.md#scope) says what a key may do, and this key cannot have one of
the scopes in the request. No key was made.

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"label": "reports", "scopes": ["reed"]}' | jq .
```

```text
{
  "status": 422,
  "title": "A tenant key cannot hold these scopes",
  "type": "https://vcon-server.com/problems/bad-scopes"
}
```

## Check these, in this order {#what-to-do}

### 1. The names

A key of a [tenant](@/docs/glossary.md#tenant) can have these, each once, and at least one: `write`, `read`, `delete`,
`legal`, `audit` and `tenant_admin`. Here `reed` is written wrong.

### 2. Who asks

At `POST /tenant/keys`, `tenant_admin` is not allowed: only the operator makes the key of an
administrator, at `POST /admin/tenants/{id}/keys`.

`admin` and `metrics` belong to the operator. Such a key is made on the server itself, with
`vcon-server key create --operator`.

### 3. The operator set a limit

The operator can limit which scopes the keys of a tenant have. He sees the limit with this
command on the server. `null` means that there is none:

```sh
sudo -u vcon vcon-server tenant role-cap "$TENANT" --config "$CONFIG" | jq -c .role_cap
```

```text
null
```

See [a tenant's role cap](@/docs/roles-and-scopes.md#set-a-tenant-s-role-cap).

## How to see that it is repaired

The key is made. The answer has it in the member `token`, this once and never again. Here only
the status is printed:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"label": "reports", "scopes": ["read"]}'
```

```text
201
```

## Can I send the request again?

Yes, with other scopes.

## Related

- [`bad-expiry`](@/problems/bad-expiry.md): the scopes are right, and the time is not.
- [Keys and scopes](@/docs/keys-and-scopes.md)
