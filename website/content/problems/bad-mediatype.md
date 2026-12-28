+++
title = "bad-mediatype"
template = "problem.html"
[extra]
status = 422
problem_title = "A mediatype is not a type and a subtype"
areas = ["content"]
+++

## What happened {#when}

`mediatype` says what kind of file a recording, an attachment or a result is. It has two
words with a slash between them, such as `audio/x-wav`. This one does not. Nothing was
stored.

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c36",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0], "dialog": [0]}],
  "dialog": [{"type": "text", "start": "2026-12-27T12:00:00Z", "parties": 0,
              "mediatype": "txt", "encoding": "none", "body": "Hello"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "A mediatype is a string of a type, a slash and a subtype.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/dialog/0/mediatype",
  "rule": "2.2-mediatype",
  "status": 422,
  "title": "A mediatype is not a type and a subtype",
  "type": "https://vcon-server.com/problems/bad-mediatype"
}
```

## What to do {#what-to-do}

Write the media type of the file, not the end of its name:

| File | `mediatype` |
|---|---|
| WAV | `audio/x-wav` |
| MP3 | `audio/x-mp3` |
| Ogg, Opus | `audio/ogg` |
| MP4 with sound, with a picture | `audio/x-mp4`, `video/x-mp4` |
| text | `text/plain`, or `text/plain; charset=utf-8` |
| JSON | `application/json` |
| PDF | `application/pdf` |

These are the names that the [vCon](@/docs/glossary.md#vcon) draft uses for recordings. Others, such as `audio/wav`,
are stored with a warning.

## How to see that it is repaired

```sh
jq '.dialog[0].mediatype = "text/plain"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the media type is right.

## Related

- [`unsupported-media-type`](@/problems/unsupported-media-type.md): the header of the
  request is wrong, not a member of the vCon.
- [`bad-content`](@/problems/bad-content.md)
