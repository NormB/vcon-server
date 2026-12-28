+++
title = "bad-index"
template = "problem.html"
[extra]
status = 422
problem_title = "An index names no element of its array"
areas = ["content"]
+++

## What happened {#when}

Inside a [vCon](@/docs/glossary.md#vcon), one part names another by its number: `"parties": [0, 1]` in a recording
means the first and the second entry of `parties`. A number here is not a whole number, or
there is no entry with it. Nothing was stored.

This vCon has two parties, and the session names a third:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c34",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "duration": 61, "parties": [1, 2]}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "A session's parties is an array of indices of parties.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/sessions/0/parties",
  "rule": "4.2.3-range",
  "status": 422,
  "title": "An index names no element of its array",
  "type": "https://vcon-server.com/problems/bad-index"
}
```

## Check these, in this order {#what-to-do}

### 1. The program counts from 1

Counting starts at 0. This prints the number of each entry:

```sh
jq -c '.parties | to_entries[]' call.vcon
```

```text
{"key":0,"value":{"tel":"+15555550100"}}
{"key":1,"value":{"tel":"+15555550101"}}
```

### 2. The number is text

`"0"` and `0.0` are not taken. Write `0`.

### 3. An entry was removed

If you take an entry out of `parties` or `dialog`, all after it move up by one, and each
number that names them is wrong. Put `{}` in its place instead.

### 4. A list is needed, or must not be there

`detail` says it. `parties` of a session is always a list: `[0]`, not `0`. `party` of an
event or an attachment is one number.

## How to see that it is repaired

```sh
jq '.sessions[0].parties = [0, 1]' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the numbers are right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
