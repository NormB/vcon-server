+++
title = "bad-content"
template = "problem.html"
[extra]
status = 422
problem_title = "Inline or external content is not well formed"
areas = ["content"]
+++

## What happened {#when}

A recording, a text or a file can be inside the [vCon](@/docs/glossary.md#vcon), in `body`, or outside, at a `url`.
Each way needs something beside it, and here it is missing or does not fit. Nothing was
stored.

This recording is at a `url`, and there is no hash of the file. Without it nobody could
prove later that the file is still the same:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c37",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0], "dialog": [0]}],
  "dialog": [{"type": "recording", "start": "2026-12-27T12:00:00Z", "parties": [0],
              "mediatype": "audio/x-wav", "url": "https://files.example.com/call.wav"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "An object with url has content_hash.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/dialog/0/content_hash",
  "rule": "2.4-content-hash",
  "status": 422,
  "title": "Inline or external content is not well formed",
  "type": "https://vcon-server.com/problems/bad-content"
}
```

## What to do {#what-to-do}

`pointer` names the entry and the member.

### The content is at a url

- `url` begins with `https://`. `http://` and the path of a file are not taken.
- `content_hash` is the hash of the file: `sha512-` and then the hash in base64url. This
  makes it:

  ```sh
  printf 'the recording' > call.wav
  HASH=sha512-$(openssl dgst -sha512 -binary call.wav | openssl base64 -A | tr '+/' '-_' | tr -d '=')
  echo "$HASH"
  ```

  ```text
  sha512-<hash>
  ```

  A hash as `sha512sum` prints it, in the digits `0` to `9` and `a` to `f`, is not taken.

### The content is in the vCon

`encoding` says how it is written in `body`:

| `encoding` | `body` | For |
|---|---|---|
| `none` | the text itself | text |
| `base64url` | the bytes in base64url | sound, pictures, PDF |
| `json` | a JSON value, not in quotes | JSON |

base64url is base64 with `-` for `+`, `_` for `/`, and no `=` at the end:

```sh
printf 'note' | openssl base64 -A | tr '+/' '-_' | tr -d '='; echo
```

```text
bm90ZQ
```

If there is a `content_hash` beside a `body` and no `url`, it has to be the hash of that
content. Most often the content was changed afterwards. Make the hash again, or leave it
out.

## How to see that it is repaired

```sh
jq --arg hash "$HASH" '.dialog[0].content_hash = $hash' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the content is right.

## Related

- [`url-unfetched`](@/problems/url-unfetched.md): the hash is there, and the file could not
  be fetched.
- [`bad-mediatype`](@/problems/bad-mediatype.md)
