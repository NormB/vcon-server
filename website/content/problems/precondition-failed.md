+++
title = "precondition-failed"
template = "problem.html"
[extra]
status = 412
problem_title = "If-Match does not name the current version"
areas = ["store", "erase"]
+++

## What happened {#when}

The version that you named in the header `If-Match` is not the current one. The
usual reason: somebody else changed the [vCon](@/docs/glossary.md#vcon) after you read it. The server refused
your change so that the other one is not lost.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c17
NEWER="{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": [{}]}"
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
curl -sS -X PUT "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -H 'If-Match: "00000000000000000000000000000000"' -d "$NEWER" | jq .
```

```text
{
  "status": 412,
  "title": "If-Match does not name the current version",
  "type": "https://vcon-server.com/problems/precondition-failed"
}
```

## Check these, in this order {#what-to-do}

### 1. The vCon was changed after you read it

Read it again, and keep the new `ETag`:

```sh
curl -sS -D headers.txt "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" -o current.vcon
ETAG=$(tr -d '\r' < headers.txt | sed -n 's/^etag: //p')
```

Make your change in this newer content, not in the old one. Then send it with the new
`ETag`:

```sh
jq -c '.parties = [{}]' current.vcon > changed.vcon
curl -sS -o /dev/null -w '%{http_code}\n' -X PUT "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" \
  -H "If-Match: $ETAG" -H "Content-Type: application/vcon" --data-binary @changed.vcon
```

```text
200
```

### 2. The header is not written as it must be

It is one id between two quotation marks, `If-Match: "3f0c…"`. The server does not
take `*`, a value that begins with `W/`, or a list. In a shell the quotation marks
are easily lost: `echo "$ETAG"` has to show them.

## Can I send the request again?

Not as it is: the answer stays the same. Read first, then send with the new `ETag`.
Do not let a program do that blindly, or it overwrites the change of the other one
after all.

## Related

- [`precondition-required`](@/problems/precondition-required.md)
- [Versions of a vCon](@/docs/storing-vcons.md#versions)
