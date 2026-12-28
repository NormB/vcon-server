+++
title = "bad-redacted-string"
template = "problem.html"
[extra]
status = 422
problem_title = "A redacted string is not well formed"
areas = ["content"]
+++

## What happened {#when}

Single words can be taken out of a [vCon](@/docs/glossary.md#vcon), for example the number of a bank account. In the
text there is then `__REDACTED_REF_1`, and the list `redacted_strings` says what kind of
data number 1 was. An entry in this list is not right. Nothing was stored.

Here two entries have the same number:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c3d",
  "created_at": "2026-12-27T12:00:00Z",
  "subject": "Account __REDACTED_REF_1 of __REDACTED_REF_2",
  "redacted_strings": [{"ref": 1, "type": "FIN_ID_NUM"}, {"ref": 1}],
  "parties": [{}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "No two redacted strings have the same ref, so a vCon has 99999 of them at most. Stricter reading: a ref \"uniquely identifies\" its substring.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/redacted_strings/1/ref",
  "rule": "4.8.1-unique",
  "status": 422,
  "title": "A redacted string is not well formed",
  "type": "https://vcon-server.com/problems/bad-redacted-string"
}
```

## What to do {#what-to-do}

| Not taken | Right |
|---|---|
| two entries with the same `ref` | a number of its own for each place in the text |
| no `ref`, `"ref": "1"`, `"ref": 0` | `"ref": 1`: a whole number from 1 to 99999 |
| `"type": 4` | text, such as `"FIN_ID_NUM"` |
| `"redacted_strings": {…}` | a list: `[{…}]` |

An entry can have `orig`, the original text. Do not send it if the point is that nobody
reads it.

## How to see that it is repaired

```sh
jq '.redacted_strings[1].ref = 2' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the list is right.

## Related

- [`bad-prior-version`](@/problems/bad-prior-version.md): the link to the vCon with the
  whole text.
