+++
title = "purpose-not-allowed"
template = "problem.html"
[extra]
status = 403
problem_title = "The consent record does not list this purpose"
areas = ["consent"]
needs = "a tenant that asks for consent, <code>consent_required = true</code>, and a vCon with a consent for <code>support</code>"
before = '''
small 64 | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
curl -sS -f -o /dev/null -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c64/consent" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d '{"purposes": ["support"], "scope": "full"}'
settings '{"consent_required": true}'
'''
after = '''
settings '{"consent_required": null}'
curl -sS -f -o /dev/null -X DELETE "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c64/consent" -H "Authorization: Bearer $KEY"
'''
+++

## What happened {#when}

For each [vCon](@/docs/glossary.md#vcon), a [consent record](@/docs/glossary.md#consent-record) says for which purposes it may be read. Your request named
another purpose. Nothing was given out.

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c64" -H "Authorization: Bearer $KEY" -H "Purpose: billing" | jq .
```

```text
{
  "status": 403,
  "title": "The consent record does not list this purpose",
  "type": "https://vcon-server.com/problems/purpose-not-allowed"
}
```

## Check these, in this order {#what-to-do}

### 1. The word is written in another way

This prints the purposes of the record:

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c64/consent" -H "Authorization: Bearer $KEY" | jq -c .purposes
```

```text
["support"]
```

If one of them is what you are doing, use that word. Do not name a purpose that is not true: the
server writes it into the audit log with the name of your key.

### 2. The people agreed to your purpose, and it is not in the record

Then somebody with a key that has the [scope](@/docs/glossary.md#scope) `write` adds it. The request replaces the whole
record, so name the old purposes too:

```sh
curl -sS -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c64/consent" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -d '{"purposes": ["support", "billing"], "scope": "full"}' | jq -c .purposes
```

```text
["support","billing"]
```

### 3. They did not agree

Then the answer is right, and you cannot read this vCon for that purpose.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c64" -H "Authorization: Bearer $KEY" -H "Purpose: billing"
```

```text
200
```

## Can I send the request again?

Only with a purpose that is in the record.

## Related

- [`consent-required`](@/problems/consent-required.md): there is no record at all.
- [Consent records](@/docs/http-api.md#consent-records)
