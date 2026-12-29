+++
title = "too-large"
template = "problem.html"
[extra]
status = 413
problem_title = "The body is over the size limit"
areas = ["store", "mcp"]
+++

## What happened {#when}

What you sent is larger than the server takes. Unless its configuration says
otherwise, that is 16 MiB for a request, and 64 MiB for a compressed [vCon](@/docs/glossary.md#vcon) after it is
unpacked. Nothing was stored.

Here are 17 million bytes:

```sh
head -c 17000000 /dev/zero | curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @- | jq .
```

```text
{
  "status": 413,
  "title": "The body is over the size limit",
  "type": "https://vcon-server.com/problems/too-large"
}
```

## Check these, in this order {#what-to-do}

### 1. The answer has a `detail`

Then it is not about the length:

- **So many small values** that the server would need more than 64 MiB of memory for
  them, for example a list of a million numbers. This limit is fixed. Put the list
  into a file and name its address in the vCon, or put it into a `body` as text.
- **A message to `POST /mcp`** that would need more memory than your [tenant](@/docs/glossary.md#tenant) may use,
  alone or with a file that the vCon refers to by `url`.
  Send the vCon to `POST /vcons` instead.

### 2. A recording is inside the vCon

Audio inside a vCon is by far the most usual cause. This prints the length of the
`body` of each dialog, in characters:

```sh
printf '%s' '{"vcon": "0.5.0", "dialog": [{"type": "recording", "body": "UklGRg"}, {"type": "text"}]}' > call.vcon
jq -c '[.dialog[] | .body // "" | length]' call.vcon
```

```text
[6,0]
```

Put the recording on a web server, and write its address and its hash into the vCon
in place of `body` and `encoding`:

```sh
printf 'the recording' > call.wav
printf '"url": "https://files.example.com/call.wav", "content_hash": "sha512-%s"\n' \
  "$(openssl dgst -sha512 -binary call.wav | openssl base64 -A | tr '+/' '-_' | tr -d '=')"
```

```text
"url": "https://files.example.com/call.wav", "content_hash": "sha512-<hash>"
```

### 3. It is text, and long

Send it compressed. Text usually shrinks to a small part of its length. The `-n` leaves
out the time, so that the same vCon always gives the same bytes and can be sent twice:

```sh
jq -cn '{vcon: "0.5.0", uuid: "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1d", created_at: "2026-12-27T12:00:00Z", parties: [], subject: ("word " * 4000000)}' > long.vcon
wc -c < long.vcon
gzip -cn long.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon+gzip" --data-binary @-
```

```text
20000125
201
```

### 4. The limit of the server is too low for you

The operator can raise it. In the configuration, then restart the server:

```toml
[limits]
body = 33554432
```

More memory is needed for that: see
[the bodies held at once](@/docs/configuration.md#the-bodies-held-at-once).

## Can I send the request again?

Not as it is: the answer stays the same.

## Related

- [Files at a url](@/docs/storing-vcons.md#files-at-a-url)
- [Fixed limits](@/docs/configuration.md#fixed-limits)
- A proxy can have a limit of its own. Its answer is not a problem document; in nginx
  it is `client_max_body_size`.
