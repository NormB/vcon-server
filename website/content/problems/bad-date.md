+++
title = "bad-date"
template = "problem.html"
[extra]
status = 422
problem_title = "A date is not an RFC 3339 date and time"
areas = ["content"]
+++

## What happened {#when}

A date in the [vCon](@/docs/glossary.md#vcon) is not written as it must be: the day, a `T`, the time with seconds,
and the distance from UTC, for example `2026-12-27T12:00:00Z`. `Z` means UTC. Nothing was
stored.

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2e", "created_at": "2026-12-27 12:00:00", "parties": []}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "created_at is an RFC 3339 date and time with an offset.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/created_at",
  "rule": "4.1.5-date",
  "status": 422,
  "title": "A date is not an RFC 3339 date and time",
  "type": "https://vcon-server.com/problems/bad-date"
}
```

`pointer` says which date it is. `/sessions/0/start` is the `start` of the first session.

## What to do {#what-to-do}

| Not taken | Why | Right |
|---|---|---|
| `"2026-12-27"` | no time | `"2026-12-27T12:00:00Z"` |
| `"2026-12-27 12:00:00Z"` | a space in place of `T` | `"2026-12-27T12:00:00Z"` |
| `"2026-12-27T12:00:00"` | nobody knows in which time zone | `"2026-12-27T07:00:00-05:00"` |
| `"2026-12-27T12:00Z"` | no seconds | `"2026-12-27T12:00:00Z"` |
| `1798372800` | a number | see below |

`date` turns the number of seconds since 1970 into the right form:

```sh
date -u -d @1798372800 +%Y-%m-%dT%H:%M:%SZ
```

```text
2026-12-27T12:00:00Z
```

In Python it is `datetime.now(timezone.utc).isoformat()`, and in JavaScript
`new Date().toISOString()`.

## How to see that it is repaired

```sh
jq '.created_at = "2026-12-27T12:00:00Z"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the date is right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
- [`missing-created-at`](@/problems/missing-created-at.md)
