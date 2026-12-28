+++
title = "bad-dialog"
template = "problem.html"
[extra]
status = 422
problem_title = "A dialog is not well formed"
areas = ["content"]
+++

## What happened {#when}

`dialog` holds what was said or written: recordings, texts, and calls that did not go
through. One entry lacks something that its type needs, or has something it must not have.
Nothing was stored.

Here a call that nobody answered does not say how it ended:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c30",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0, 1], "dialog": [0]}],
  "dialog": [{"type": "incomplete", "start": "2026-12-27T12:00:00Z", "parties": [0, 1]}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "An incomplete dialog has disposition.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/dialog/0/disposition",
  "rule": "4.5.8-must",
  "status": 422,
  "title": "A dialog is not well formed",
  "type": "https://vcon-server.com/problems/bad-dialog"
}
```

## What to do {#what-to-do}

`pointer` names the dialog, counted from 0, and the member. `detail` says what has to be
there.

| Rule | What is wrong | Repair |
|---|---|---|
| `4.5.1-empty` | no `type` | `"type": "recording"`, `"text"` or `"incomplete"` |
| `4.5.8-must` | a call that did not go through, without the reason | `"disposition": "no-answer"`, `"busy"`, `"failed"` or another of the draft |
| `4.5.1-table5-x` | `incomplete`, and it has content | take `body` or `url` and all that belongs to it out, or change the `type` |
| `4.5.5-inline` | a `body`, and nothing says what it is | `"mediatype": "audio/x-wav"`, or `"text/plain"` |
| `4.5.3-duration` | `"61"`, or less than 0 | seconds as a number: `61` or `61.5` |
| `4.5-types` | a file name or an identifier that is not text | put it in quotes |
| `4.5.4-channels` | a recording with several channels does not say who is on which | one entry in `parties` for each channel: `"parties": [0, 1]` |
| `4.5.9-session-id` | `session_id` is only text | `{"local": "…", "remote": "…"}` |
| `4.5.12-type`, `4.5.12-members` | a part that was cut out has no beginning or no end | a list of objects, each with `start` and `end` |

A dialog that only holds a place is `{}`.

For a [vCon](@/docs/glossary.md#vcon) of version 0.4.0 the rules have other numbers, and `detail` says the same way
what is wrong.

## How to see that it is repaired

```sh
jq '.dialog[0].disposition = "no-answer"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the dialog is right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
- [`bad-content`](@/problems/bad-content.md): the recording or the text itself.
- [`missing-session`](@/problems/missing-session.md)
