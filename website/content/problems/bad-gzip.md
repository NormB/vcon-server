+++
title = "bad-gzip"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is marked gzip but is not"
areas = ["content"]
+++

## What happened {#when}

You sent something as a file that is compressed with `gzip`, and it cannot be unpacked.
Nothing was stored.

The server takes it for gzip if the header `Content-Type` says so, or if the first two
bytes are those of a gzip file. Here the header says so, and the file is not compressed:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c41", "created_at": "2026-12-27T12:00:00Z", "parties": []}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon+gzip" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The body is marked gzip but is not",
  "type": "https://vcon-server.com/problems/bad-gzip"
}
```

## Check these, in this order {#what-to-do}

### 1. The file is not compressed

`gzip` says so. It says nothing if the file is good:

```sh
gzip -t < call.vcon || true
```

```text

gzip: stdin: not in gzip format
```

Compress it, or send it with `Content-Type: application/vcon`:

```sh
gzip -cn call.vcon > call.vcon.gz
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon+gzip" --data-binary @call.vcon.gz
```

```text
201
```

### 2. The file is not complete

`gzip -t` then says `unexpected end of file`. Make the file again, and look whether it was
copied completely. With `curl`, use `--data-binary`: `-d` changes the bytes.

### 3. It is compressed in another way

`zip`, `zstd` and `xz` are not taken.

## Can I send the request again?

Yes, when the file and the header fit.

## Related

- [`unsupported-media-type`](@/problems/unsupported-media-type.md)
- [`too-large`](@/problems/too-large.md): it is too large after it is unpacked.
