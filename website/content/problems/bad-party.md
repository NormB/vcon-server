+++
title = "bad-party"
template = "problem.html"
[extra]
status = 422
problem_title = "A party is not well formed"
areas = ["content"]
+++

## What happened {#when}

`parties` lists the people and systems that took part in the conversation. A member of one
of them has the wrong form. Nothing was stored.

Here the telephone number is a number and not text:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2f", "created_at": "2026-12-27T12:00:00Z", "parties": [{"tel": 15550100}]}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "A party's tel, sip, stir, mailto, name, did, validation, gmlpos, uuid, type, org and dept are strings.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/parties/0/tel",
  "rule": "4.4-types",
  "status": 422,
  "title": "A party is not well formed",
  "type": "https://vcon-server.com/problems/bad-party"
}
```

## What to do {#what-to-do}

`pointer` names the party, counted from 0, and the member.

| Not taken | Right |
|---|---|
| `"tel": 15550100` | `"tel": "+15555550100"` |
| `"name": null` | leave `name` out |
| `"did": "alice"` | `"did": "did:web:example.com"`: a [decentralized identifier](https://www.w3.org/TR/did/), not a name |
| `"civicaddress": "Main Street 1"` | `"civicaddress": {"country": "US", "a3": "Austin"}` |
| `"civicaddress": {"Country": "US"}` | the names in lower case |

A party about whom you know nothing is `{}`.

## How to see that it is repaired

```sh
jq '.parties[0].tel = "+15555550100"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the party is right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
- [`bad-index`](@/problems/bad-index.md): something names a party that is not there.
