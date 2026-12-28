+++
title = "bad-query"
template = "problem.html"
[extra]
status = 400
problem_title = "The query is not one this route takes"
areas = ["read", "admin"]
+++

## What happened {#when}

The part of the address after the `?`, or the body of a search, has something that
the server does not know or cannot read. It refuses that rather than ignore it, so
that a spelling mistake does not give you a wrong list. Nothing was read.

Here a date has no time:

```sh
curl -sS "$URL/vcons?since=2026-12-01" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 400,
  "title": "The query is not one this route takes",
  "type": "https://vcon-server.com/problems/bad-query"
}
```

## Check these, in this order {#what-to-do}

### 1. A name is misspelled, unknown or there twice

| Address | Takes |
|---|---|
| `GET /vcons` | `limit`, `cursor`, `since`, `until` |
| `GET /vcons/{uuid}` and the reads under `/legal/` | `view=masked`, or `reveal=` with one of `parties`, `subject`, `dialog`, `analysis`, `links`, `all`, `audio`. Never both |
| `GET /audit`, `GET /admin/audit` | `after`, `limit` |
| `GET /audit/checkpoints`, `GET /admin/audit/checkpoints` | `after` |
| `GET /audit/checkpoint-keys`, `GET /admin/audit/checkpoint-keys` | nothing |
| `DELETE /admin/tenants/{id}` | `force=true` or `force=false` |

### 2. A value cannot be read

- **A time** needs a date, a time and an offset: `2026-12-01T00:00:00Z`.
- **A `+` in a time** means a space in an address. Write `%2B`, or use a time that
  ends with `Z`. `curl` does it for you with `--data-urlencode`, as below.
- **`limit`** is 1 to 1000 for [vCons](@/docs/glossary.md#vcon) and 1 to 10000 for the audit log.

### 3. The cursor is an old one

`cursor` is the `next` of the page before, unchanged. After the key of the [tenant](@/docs/glossary.md#tenant) was
rotated, some cursors are no longer good. Begin the list again without `cursor`.

### 4. It is a search

The body of `POST /vcons/search` is one JSON object. See
[search vCon text](@/docs/search-text.md) for its members and limits.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -G "$URL/vcons" -H "Authorization: Bearer $KEY" \
  --data-urlencode "since=2026-12-01T00:00:00+01:00" --data-urlencode "limit=10"
```

```text
200
```

## Can I send the request again?

Yes, corrected. As it is, the answer stays the same.

## Related

- [Listing](@/docs/http-api.md#listing)
- [HTTP API](@/docs/http-api.md)
