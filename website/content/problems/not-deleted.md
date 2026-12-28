+++
title = "not-deleted"
template = "problem.html"
[extra]
status = 409
problem_title = "The vCon is not deleted"
areas = ["erase"]
+++

## What happened {#when}

You asked to restore a [vCon](@/docs/glossary.md#vcon) that is not deleted. It is there and can be read, so
there was nothing to do.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1b
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
curl -sS -X POST "$URL/legal/vcons/$UUID/restore" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 409,
  "title": "The vCon is not deleted",
  "type": "https://vcon-server.com/problems/not-deleted"
}
```

## What to do {#what-to-do}

Nothing, if you wanted the vCon back: somebody else restored it, or it was never
deleted.

If you wanted an **older version** back, a restore is the wrong tool. Read the older
version and store it again with `PUT`. These are the versions that are kept:

```sh
curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $KEY" | jq -r '.[] | "\(.version) current=\(.current)"'
```

```text
<version id> current=true
```

## Can I send the request again?

Yes, it changes nothing.

## Related

- [`gone`](@/problems/gone.md)
- [Retention and legal holds](@/docs/retention-and-holds.md)
