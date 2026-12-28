+++
title = "bad-path-version"
template = "problem.html"
[extra]
status = 400
problem_title = "The path's version is not a version id"
areas = ["read"]
+++

## What happened {#when}

The server keeps the older versions of a [vCon](@/docs/glossary.md#vcon) for a time, each with an id of 32
digits from `0` to `f`, in lower case. The end of this address is not such an id.
Versions are not numbered 1, 2, 3.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c13", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
curl -sS "$URL/legal/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c13/versions/1" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 400,
  "title": "The path's version is not a version id",
  "type": "https://vcon-server.com/problems/bad-path-version"
}
```

## What to do {#what-to-do}

Ask for the versions that there are, the oldest first:

```sh
curl -sS "$URL/legal/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c13/versions" -H "Authorization: Bearer $KEY" | jq -r '.[] | "\(.version) \(.stored_at)"'
```

```text
<version id> <time>
```

Put one of these ids at the end of the address:

```sh
VERSION=$(curl -sS "$URL/legal/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c13/versions" -H "Authorization: Bearer $KEY" | jq -r '.[0].version')
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/legal/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c13/versions/$VERSION" -H "Authorization: Bearer $KEY"
```

```text
200
```

The header `ETag` of a read holds the same id between quotation marks. Leave the
marks out here.

## Can I send the request again?

Yes, corrected. Nothing was read.

## Related

- [Versions of a vCon](@/docs/storing-vcons.md#versions)
- [The legal routes](@/docs/http-api.md#legal)
