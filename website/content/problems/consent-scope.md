+++
title = "consent-scope"
template = "problem.html"
[extra]
status = 403
problem_title = "The consent record's scope does not allow this view"
areas = ["consent"]
needs = "a tenant that asks for consent, <code>consent_required = true</code>, and a vCon whose consent has the scope <code>summary</code>"
before = '''
small 66 | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
curl -sS -f -o /dev/null -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c66/consent" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d '{"purposes": ["support"], "scope": "summary"}'
settings '{"consent_required": true}'
'''
after = '''
settings '{"consent_required": null}'
'''
+++

## What happened {#when}

The people agreed that this [vCon](@/docs/glossary.md#vcon) is read without their names, numbers and words: the [consent
record](@/docs/glossary.md#consent-record) has the scope `summary`. Your request asked for more. Nothing was given out.

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c66" -H "Authorization: Bearer $KEY" -H "Purpose: support" | jq .
```

```text
{
  "status": 403,
  "title": "The consent record's scope does not allow this view",
  "type": "https://vcon-server.com/problems/consent-scope"
}
```

## What to do {#what-to-do}

### Read the masked view

It has the structure of the vCon, and what tells about a person is replaced:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c66?view=masked" -H "Authorization: Bearer $KEY" -H "Purpose: support"
```

```text
200
```

Do not add `reveal` to the address: it asks for a part without the mask, and `summary` does not
allow that either.

### Or the people agreed to more

Then somebody with a key that has the scope `write` changes the record. It is replaced as a
whole, so name the purposes too:

```sh
curl -sS -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c66/consent" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -d '{"purposes": ["support"], "scope": "full"}' | jq -r .scope
```

```text
full
```

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c66" -H "Authorization: Bearer $KEY" -H "Purpose: support"
```

```text
200
```

## Can I send the request again?

Yes, with `?view=masked`.

## Related

- [`purpose-not-allowed`](@/problems/purpose-not-allowed.md),
  [`consent-required`](@/problems/consent-required.md)
- [Reading under consent](@/docs/http-api.md#reading-under-consent)
