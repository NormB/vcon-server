+++
title = "consent-required"
template = "problem.html"
[extra]
status = 403
problem_title = "The vCon has no consent in force: no record, revoked or expired"
areas = ["consent"]
needs = "a tenant that asks for consent, <code>consent_required = true</code>, and a vCon without a consent record"
before = '''
small 65 | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
settings '{"consent_required": true}'
'''
after = '''
settings '{"consent_required": null}'
'''
+++

## What happened {#when}

In this [tenant](@/docs/glossary.md#tenant) a [vCon](@/docs/glossary.md#vcon) can be read only if a consent record says that the people agreed. For this
vCon there is none, or it is no longer valid. Nothing was given out.

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c65" -H "Authorization: Bearer $KEY" -H "Purpose: support" | jq .
```

```text
{
  "status": 403,
  "title": "The vCon has no consent in force: no record, revoked or expired",
  "type": "https://vcon-server.com/problems/consent-required"
}
```

A uuid that the server does not have gets the same answer.

## Check these, in this order {#what-to-do}

### 1. Look at the record

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c65/consent" -H "Authorization: Bearer $KEY"
```

```text
404
```

`404` means that there is none. If there is one, look at `expires_at`, when it ends, and whether
it was revoked. **If somebody revoked it, he said no, and the vCon stays closed.**

### 2. The people agreed, and nobody wrote it down

Then somebody with a key that has the [scope](@/docs/glossary.md#scope) `write` writes the record. `scope` is `full` for the
whole vCon, or `summary` for a view without names and numbers:

```sh
curl -sS -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c65/consent" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -d '{"purposes": ["support"], "scope": "full"}' | jq -c '[.purposes, .scope]'
```

```text
[["support"],"full"]
```

This also makes a revoked record valid again, so do it only when the people agreed again. Let the
producer write the record each time it stores a vCon.

### 3. The tenant does not need this

Then its administrator turns the rule off: `"consent_required": false`, with
`PUT /tenant/settings`.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c65" -H "Authorization: Bearer $KEY" -H "Purpose: support"
```

```text
200
```

## Can I send the request again?

Yes, when there is a record.

## Related

- [`purpose-not-allowed`](@/problems/purpose-not-allowed.md),
  [`consent-scope`](@/problems/consent-scope.md): there is a record, and it allows less.
- [Consent records](@/docs/http-api.md#consent-records)
