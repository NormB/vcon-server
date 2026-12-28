+++
title = "unsupported-extension"
template = "problem.html"
[extra]
status = 422
problem_title = "An extension the vCon needs is not supported"
areas = ["content"]
+++

## What happened {#when}

The [vCon](@/docs/glossary.md#vcon) says in `critical`: whoever does not know this extension must refuse me. The
server does not know it, so it did. Nothing was stored.

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c3f", "created_at": "2026-12-27T12:00:00Z", "parties": [], "extensions": ["example_crm"], "critical": ["example_crm"]}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "An extension the vCon needs is not supported",
  "type": "https://vcon-server.com/problems/unsupported-extension"
}
```

## Check these, in this order {#what-to-do}

### 1. Is it really critical?

This prints the names:

```sh
jq -c '.critical + .must_support' call.vcon
```

```text
["example_crm"]
```

If a reader can use the vCon without knowing the extension, the name does not belong in
`critical`. Leave it in `extensions` only:

```sh
jq 'del(.critical)' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

A [signed vCon](@/docs/glossary.md#signed-vcon) cannot be changed. The producer has to make and sign it again.

### 2. It is critical, and the server may store it all the same

vcon-server does not read what an extension says. The operator decides whether it is right
to store such vCons, for all [tenants](@/docs/glossary.md#tenant). In the configuration, before the first line that
begins with `[`; then restart the server:

```toml
supported_critical = ["example_crm"]
```

## Can I send the request again?

Yes, after one of these.

## Related

- [Extensions in critical](@/docs/configuration.md#extensions-in-critical)
- [`bad-extensions`](@/problems/bad-extensions.md)
