+++
title = "precondition-required"
template = "problem.html"
[extra]
status = 428
problem_title = "If-Match must name the current version"
areas = ["store", "erase"]
+++

## What happened {#when}

To replace a [vCon](@/docs/glossary.md#vcon), or to erase a party from it, you have to say which version you
have read. The request did not. Without this rule two programs could overwrite each
other and nobody would notice. Nothing was changed.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c16
NEWER="{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": [{}]}"
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
curl -sS -X PUT "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$NEWER" | jq .
```

```text
{
  "status": 428,
  "title": "If-Match must name the current version",
  "type": "https://vcon-server.com/problems/precondition-required"
}
```

## What to do {#what-to-do}

1. Read the vCon. The header `ETag` of the answer is the id of the current version,
   between quotation marks:

   ```sh
   ETAG=$(curl -sS -o /dev/null -D - "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //p')
   echo "$ETAG"
   ```

   ```text
   "<version id>"
   ```

2. Send it back in the header `If-Match`, with the quotation marks:

   ```sh
   curl -sS -o /dev/null -w '%{http_code}\n' -X PUT "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" \
     -H "If-Match: $ETAG" -H "Content-Type: application/vcon" -d "$NEWER"
   ```

   ```text
   200
   ```

## Can I send the request again?

Yes, with `If-Match`.

## Related

- [`precondition-failed`](@/problems/precondition-failed.md): the version that you
  named is no longer the current one.
- [Versions of a vCon](@/docs/storing-vcons.md#versions)
