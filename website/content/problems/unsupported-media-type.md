+++
title = "unsupported-media-type"
template = "problem.html"
[extra]
status = 415
problem_title = "This media type is not taken"
areas = ["store", "read"]
+++

## What happened {#when}

The header `Content-Type` says what kind of data a request holds, and it named a
kind that this address does not take. The data was not looked at, and nothing was
stored.

The usual cause is `curl` with `-d` and no `Content-Type`. It then says that the
data is a web form:

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -d '{"vcon": "0.5.0"}' | jq .
```

```text
{
  "status": 415,
  "title": "This media type is not taken",
  "type": "https://vcon-server.com/problems/unsupported-media-type"
}
```

## What to do {#what-to-do}

Send the header that fits the address:

| Request | `Content-Type` |
|---|---|
| `POST /vcons`, `PUT /vcons/{uuid}` | `application/vcon`, `application/json`, or `application/vcon+gzip` for a compressed vCon |
| `POST /vcons/search` | `application/json` |

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" -d '{
    "vcon": "0.5.0",
    "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c11",
    "created_at": "2026-12-27T12:00:00Z",
    "parties": []
  }'
```

```text
201
```

`201` means stored. A second time you get `200`: it is there already.

## Can I send the request again?

Yes, with the right header.

## Related

- [Storing vCons](@/docs/storing-vcons.md)
- [`bad-gzip`](@/problems/bad-gzip.md)
