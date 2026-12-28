+++
title = "bad-member-type"
template = "problem.html"
[extra]
status = 422
problem_title = "A member is not of the type its draft gives it"
areas = ["content"]
+++

## What happened {#when}

One of the large parts of the [vCon](@/docs/glossary.md#vcon) has the wrong kind of value: a list was expected, and
there is something else, or `subject` is not text. Nothing was stored.

Here there is one party, and it is not in a list:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c35", "created_at": "2026-12-27T12:00:00Z", "parties": {"tel": "+15555550100"}}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "parties is an array of objects.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/parties",
  "rule": "4.1.11-type",
  "status": 422,
  "title": "A member is not of the type its draft gives it",
  "type": "https://vcon-server.com/problems/bad-member-type"
}
```

## What to do {#what-to-do}

`pointer` names the member.

| Member | It has to be |
|---|---|
| `parties`, `sessions`, `dialog`, `events`, `analysis`, `attachments` | a list of objects: `[{…}, {…}]`, also when there is only one |
| `subject` | text |

- Nothing in it: write `[]`, or leave the member out. `null` is not taken.
- A list of plain values, `["+15555550100"]`, is not taken either: write
  `[{"tel": "+15555550100"}]`.

If one program writes a list only when there are two entries, an XML converter is the
usual reason. It has an option to make a list always.

## How to see that it is repaired

```sh
jq '.parties |= [.]' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the member is right.

## Related

- [`bad-party`](@/problems/bad-party.md), [`bad-dialog`](@/problems/bad-dialog.md): the
  list is right, and an entry in it is not.
