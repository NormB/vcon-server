+++
title = "missing-session"
template = "problem.html"
[extra]
status = 422
problem_title = "A dialog or an event has no session"
areas = ["content"]
+++

## What happened {#when}

The [vCon](@/docs/glossary.md#vcon) has a recording, a text or an event, and does not say to which connection it
belongs. In version 0.5.0 of the format the connections are in a list of their own,
`sessions`, and it is missing or empty. Nothing was stored.

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c33",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "dialog": [{"type": "text", "start": "2026-12-27T12:00:00Z", "parties": 0,
              "mediatype": "text/plain", "encoding": "none", "body": "Hello"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "sessions holds a Session Object when dialog or events holds an object. Stricter reading: an empty Dialog Object counts.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/sessions",
  "rule": "4.1.10-session-must",
  "status": 422,
  "title": "A dialog or an event has no session",
  "type": "https://vcon-server.com/problems/missing-session"
}
```

## Check these, in this order {#what-to-do}

### 1. The vCon was written for version 0.4.0

That version has no sessions. If the program that made it is older, say so in the vCon:

```sh
jq '.vcon = "0.4.0"' call.vcon > as-0.4.0.vcon
```

Then send this file. It is held to the rules of 0.4.0.

### 2. The vCon is one of 0.5.0

Add the session. It says when the connection began, who took part, and which entries of
`dialog` belong to it. The numbers count from 0:

```sh
jq '.sessions = [{"start": .dialog[0].start, "parties": [0, 1], "dialog": [0]}]' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

If you know nothing about the connection, `"sessions": [{}]` is enough.

## Can I send the request again?

Yes, when the session is there.

## Related

- [`bad-session`](@/problems/bad-session.md)
- [`not-in-version`](@/problems/not-in-version.md): other things that differ between the
  two versions.
