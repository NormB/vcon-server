+++
title = "bad-attachment"
template = "problem.html"
[extra]
status = 422
problem_title = "An attachment is not well formed"
areas = ["content"]
+++

## What happened {#when}

An attachment is a file that belongs to the conversation, such as a contract or a form. It
has to say who added it, when, and to which part of the conversation it belongs. Something
of this is missing. Nothing was stored.

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c38",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0]}],
  "attachments": [{"mediatype": "text/plain", "encoding": "none", "body": "Order 4417"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "An attachment has start: the member has no \"(optional)\" mark, and the schema of section 8.2 requires it.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/attachments/0/start",
  "rule": "4.6.2-start",
  "status": 422,
  "title": "An attachment is not well formed",
  "type": "https://vcon-server.com/problems/bad-attachment"
}
```

## What to do {#what-to-do}

The answer names one member at a time. Give the attachment all of them at once:

| Member | What it says |
|---|---|
| `start` | when it was added, as a date with a time |
| `party` | who added it: the number of the entry in `parties`, counted from 0 |
| `session` or `dialog` | to what it belongs: the number of the entry in `sessions` or `dialog` |
| `mediatype` | what kind of file it is, if it is inside the vCon |
| `purpose`, `filename` | text, if you use them |

## How to see that it is repaired

```sh
jq '.attachments[0] += {"start": "2026-12-27T12:00:00Z", "party": 0, "session": 0}' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the attachment is right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
- [`bad-content`](@/problems/bad-content.md): the file itself.
