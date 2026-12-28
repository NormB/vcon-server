+++
title = "invalid-body"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is not one this route takes"
areas = ["admin", "consent", "erase"]
+++

## What happened {#when}

Some requests have a JSON object as body that says what to do: to make a [tenant](@/docs/glossary.md#tenant) or a key, to
write down a consent, to erase a party. The server does not take this one. Nothing was changed.

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"lable": "reports", "scopes": ["read"]}' | jq .
```

```text
{
  "status": 422,
  "title": "The body is not one this route takes",
  "type": "https://vcon-server.com/problems/invalid-body"
}
```

## Check these, in this order {#what-to-do}

### 1. Is it JSON?

`jq` says where it breaks off. Common causes are a comma after the last member, and `$NAME`
inside single quotes, which the shell does not replace:

```sh
printf '%s' '{"lable": "reports", "scopes": ["read"]}' | jq -c .
```

```text
{"lable":"reports","scopes":["read"]}
```

### 2. Are the names right?

The server refuses a name that it does not know. Here it is `lable`.

| Request | Members |
|---|---|
| `POST /admin/tenants` | `name`; if you want, `retention` |
| `POST /admin/tenants/{id}/keys`, `POST /tenant/keys` | `label`, `scopes`; if you want, `expires_in_days` or `no_expiry` |
| `PUT /vcons/{uuid}/consent` | `purposes`, `scope`; if you want, `expires_at` and `granted_by` |
| `POST /vcons/{uuid}/erase-party` | `party`; if you want, `shared` |

### 3. Are the values right?

- `party` is a number without quotes. `scopes` and `purposes` are lists, also with one entry.
- The name of a tenant and the label of a key have 1 to 128 characters, no space at the
  beginning or the end, and no line break.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/tenant/keys" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"label": "reports", "scopes": ["read"]}'
```

```text
201
```

## Can I send the request again?

Yes, with another body.

## Related

- [The HTTP API](@/docs/http-api.md): the body of each request.
- [`not-json`](@/problems/not-json.md): the same for a vCon.
