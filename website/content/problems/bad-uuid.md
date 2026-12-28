+++
title = "bad-uuid"
template = "problem.html"
[extra]
status = 422
problem_title = "The uuid is not in RFC 9562 text form"
areas = ["content", "signed"]
+++

## What happened {#when}

The `uuid` of the [vCon](@/docs/glossary.md#vcon) is not written as a uuid is: 32 digits from `0` to `9` and `a` to
`f`, in groups of 8, 4, 4, 4 and 12 with a hyphen between them. Nothing was stored.

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f27b1e8d4a9c215e7f0a1b2c2b", "created_at": "2026-12-27T12:00:00Z", "parties": []}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The uuid is not in RFC 9562 text form",
  "type": "https://vcon-server.com/problems/bad-uuid"
}
```

## What to do {#what-to-do}

| Not taken | Why |
|---|---|
| `01a0c3f27b1e8d4a9c215e7f0a1b2c2b` | the hyphens are missing |
| `{01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2b}` | no brackets |
| `urn:uuid:01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2b` | nothing before it |
| `call-4417`, `4417` | this is a number of your own system; put it into an attachment or `subject`, and [make a uuid](@/docs/producers.md#make-a-version-8-uuid) |

This puts the hyphens in:

```sh
jq '.uuid |= sub("^(?<a>.{8})(?<b>.{4})(?<c>.{4})(?<d>.{4})(?<e>.{12})$"; "\(.a)-\(.b)-\(.c)-\(.d)-\(.e)")' call.vcon > repaired.vcon
jq -r .uuid repaired.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2b
201
```

In an [encrypted vCon](@/docs/glossary.md#encrypted-vcon) the uuid is in `unprotected`. There, and only there, it may also be
without hyphens.

## Can I send the request again?

Yes, when the uuid is right.

## Related

- [`missing-uuid`](@/problems/missing-uuid.md)
- [`bad-path-uuid`](@/problems/bad-path-uuid.md): the uuid in the address is wrong.
