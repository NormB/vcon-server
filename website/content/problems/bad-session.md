+++
title = "bad-session"
template = "problem.html"
[extra]
status = 422
problem_title = "A session is not well formed"
areas = ["content"]
+++

## What happened {#when}

`sessions` lists the connections of a conversation, for example one telephone call with its
beginning and its length. One of them has a member in the wrong form. Nothing was stored.

Here the length is text and not a number:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c32",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "duration": "00:01:01", "parties": [0, 1]}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "A session's duration is a number of seconds that is not negative.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/sessions/0/duration",
  "rule": "4.2.2-duration",
  "status": 422,
  "title": "A session is not well formed",
  "type": "https://vcon-server.com/problems/bad-session"
}
```

## What to do {#what-to-do}

`pointer` names the session, counted from 0, and the member.

| Not taken | Right |
|---|---|
| `"duration": "00:01:01"`, `"61"`, `-5` | `"duration": 61`: seconds |
| `"session_id": "8f2a"` | `"session_id": {"local": "…", "remote": "…"}`: the identifiers of the two ends |
| in the list `sessions` of a session: an entry without `session` or `type` | `{"session": 1, "type": "…"}`: which session it belongs to, and how |
| `"description": 1` in such an entry | `"description": "text"` |

If the call has not ended, or you do not know how long it was, leave `duration` out.

## How to see that it is repaired

```sh
jq '.sessions[0].duration = 61' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the session is right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
- [`missing-session`](@/problems/missing-session.md)
