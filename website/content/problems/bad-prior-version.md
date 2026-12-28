+++
title = "bad-prior-version"
template = "problem.html"
[extra]
status = 422
problem_title = "The link to the prior vCon is not well formed"
areas = ["content"]
+++

## What happened {#when}

A [vCon](@/docs/glossary.md#vcon) can be made from another one: a copy from which private data was taken out
(redacted), or one to which something was added (amended). It then names the vCon that it
comes from, and here that link is not complete. Nothing was stored.

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c3c",
  "created_at": "2026-12-27T12:00:00Z",
  "redacted_from": {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2cee"},
  "parties": [{}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "redacted_from is an object with a string type. Stricter reading: type has no \"(optional)\" mark.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/redacted_from/type",
  "rule": "4.1.8-from-type",
  "status": 422,
  "title": "The link to the prior vCon is not well formed",
  "type": "https://vcon-server.com/problems/bad-prior-version"
}
```

## What to do {#what-to-do}

| Rule | What is wrong | Repair |
|---|---|---|
| `4.1.8-from-type` | `redacted_from` does not say what was taken out | `"type"` with a word of your own, such as `"names"` |
| `4.1.9-from-uuid` | `amended_from` names no vCon | its `uuid` |
| `4.1.8-from-hash`, `4.1.9-from-hash` | a `url` without a hash | `content_hash` of the vCon at that address: see [`bad-content`](@/problems/bad-content.md) for how to make it |
| `4.1.8-exclusive` | both links are there | keep one. If you did both, make two vCons, one from the other |

The new vCon has a `uuid` of its own, and not the one of the vCon it comes from. The server
does not look whether the other vCon is stored.

## How to see that it is repaired

```sh
jq '.redacted_from.type = "names"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the link is right.

## Related

- [`bad-redacted-string`](@/problems/bad-redacted-string.md): single words that were taken
  out.
- [Per-party erasure](@/docs/per-party-erasure.md): the server takes out the data of one
  person.
