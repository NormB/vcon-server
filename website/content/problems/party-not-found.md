+++
title = "party-not-found"
template = "problem.html"
[extra]
status = 404
problem_title = "The vCon's current version has no party at this index"
areas = ["erase"]
needs = "a stored vCon with two parties"
before = '''
small 67 | jq -c '.parties = [{"tel": "+15555550100"}, {"tel": "+15555550101"}]' | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
'''
+++

## What happened {#when}

You wanted to erase what a [vCon](@/docs/glossary.md#vcon) holds about one person. The request names the person by a number,
the place in the list `parties`, and there is nobody at this place. Nothing was erased.

```sh
VCON="$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c67"
ETAG=$(curl -sS -o /dev/null -D - "$VCON" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //ip')
curl -sS "$VCON/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" -H "Content-Type: application/json" -d '{"party": 2}' | jq .
```

```text
{
  "status": 404,
  "title": "The vCon's current version has no party at this index",
  "type": "https://vcon-server.com/problems/party-not-found"
}
```

## What to do {#what-to-do}

The numbers begin with 0, so in a vCon with two parties they are 0 and 1. Look who is who:

```sh
curl -sS "$VCON" -H "Authorization: Bearer $KEY" | jq -c '.parties | to_entries[] | [.key, .value]'
```

```text
[0,{"tel":"+15555550100"}]
[1,{"tel":"+15555550101"}]
```

**Take the number from the vCon as it is now.** If somebody replaced it with the parties in
another order, the old number is another person. That is why the request has the header
`If-Match` with the `ETag` that you just read: if the vCon changed since then, the server erases
nothing.

If the list is empty, the vCon names nobody. If it still holds something about the person, delete
the vCon as a whole.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$VCON/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" -H "Content-Type: application/json" -d '{"party": 1}'
```

```text
200
```

## Can I send the request again?

Yes, with the right number.

## Related

- [Erase a party](@/docs/erase-party.md)
- [`precondition-failed`](@/problems/precondition-failed.md): somebody changed the vCon since you read
  it.
