+++
title = "purpose-required"
template = "problem.html"
[extra]
status = 400
problem_title = "The Purpose header is missing, or is not one token"
areas = ["consent"]
needs = "a tenant that asks for consent, <code>consent_required = true</code>, and a vCon with a consent for <code>support</code>"
before = '''
small 63 | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
curl -sS -f -o /dev/null -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c63/consent" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d '{"purposes": ["support"], "scope": "full"}'
settings '{"consent_required": true}'
'''
after = '''
settings '{"consent_required": null}'
'''
+++

## What happened {#when}

In this [tenant](@/docs/glossary.md#tenant), people agreed that their conversations are used for certain purposes. So each
request that reads [vCons](@/docs/glossary.md#vcon) has to say what it is for, in the header `Purpose`. This one does not,
or the server cannot read what it says. Nothing was given out.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "detail": "This tenant requires consent. Name what the request is for in the header Purpose: one of the purposes that the vCons' consent records list.",
  "purposes": [
    "support"
  ],
  "status": 400,
  "title": "The Purpose header is missing, or is not one token",
  "type": "https://vcon-server.com/problems/purpose-required"
}
```

## Check these, in this order {#what-to-do}

### 1. The header is missing

Choose the purpose that is **true** for your request. `purposes` in the answer names those that
people agreed to in the newest vCons. The answer for one vCon does not have this list; ask for
the list of vCons, as above. The server writes your purpose into the audit log.

### 2. The header is not one word

A purpose has 1 to 64 characters: `a` to `z`, `0` to `9`, `_`, `.` and `-`. No capital letters
and no spaces: `customer-support`, not `Customer Support`. Send the header once. This is checked
in every tenant.

### 3. It is an AI agent

The tools `vcon_get`, `vcon_list` and `vcon_search` have an argument `purpose`. Tell the agent
what it is working on.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c63" -H "Authorization: Bearer $KEY" -H "Purpose: support"
```

```text
200
```

## Can I send the request again?

Yes, with the header.

## Related

- [`purpose-not-allowed`](@/problems/purpose-not-allowed.md): nobody agreed to this purpose.
- [Reading under consent](@/docs/http-api.md#reading-under-consent)
