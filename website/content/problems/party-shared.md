+++
title = "party-shared"
template = "problem.html"
[extra]
status = 409
problem_title = "A part the erasure would touch is shared with another party"
areas = ["erase"]
needs = "a stored vCon with a recording of two parties"
before = '''
small 68 | jq -c --arg h "sha512-$(printf 'the recording' | openssl dgst -sha512 -binary | b64u)" '.parties = [{"tel": "+15555550100"}, {"tel": "+15555550101"}] | .sessions = [{dialog: [0]}] | .dialog = [{type: "recording", start: "2026-12-27T12:00:00Z", parties: [0, 1], mediatype: "audio/ogg", url: "https://files.example.com/call.ogg", content_hash: $h}]' | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
'''
+++

## What happened {#when}

You wanted to erase what a [vCon](@/docs/glossary.md#vcon) holds about one person. A part of it belongs to somebody else
too, for example a recording with both voices. The server cannot separate them, so it asks you
first. Nothing was erased.

```sh
VCON="$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c68"
ETAG=$(curl -sS -o /dev/null -D - "$VCON" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //ip')
curl -sS "$VCON/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" -H "Content-Type: application/json" -d '{"party": 0}' | jq .
```

```text
{
  "shared": {
    "analysis": [],
    "attachments": [],
    "dialog": [
      0
    ],
    "events": [],
    "sessions": []
  },
  "status": 409,
  "title": "A part the erasure would touch is shared with another party",
  "type": "https://vcon-server.com/problems/party-shared"
}
```

`shared` names the parts by their numbers, counted from 0. Here it is the first entry of
`dialog`.

## What to do {#what-to-do}

1. Look at each of these parts, and who is in it:

   ```sh
   curl -sS "$VCON" -H "Authorization: Bearer $KEY" | jq -c '.dialog[0] | [.type, .parties]'
   ```

   ```text
   ["recording",[0,1]]
   ```

2. Decide. This is not a technical question: ask who is responsible for data protection.

   - **The part may go for both.** Then send the request with `"shared": "erase"`. The recording
     is gone for the other person too, and nobody can undo it:

     ```sh
     curl -sS -o /dev/null -w '%{http_code}\n' "$VCON/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" \
       -H "Content-Type: application/json" -d '{"party": 0, "shared": "erase"}'
     ```

     ```text
     200
     ```

   - **It has to stay.** Then leave the vCon as it is. Or let the [producer](@/docs/glossary.md#producer) make a version in
     which only this voice is removed, and replace the vCon with it.

## How to see that it is repaired

The first party has no number any more, and the recording is gone:

```sh
curl -sS "$VCON" -H "Authorization: Bearer $KEY" | jq -c '[.parties[0].tel, .dialog[0].url]'
```

```text
[null,null]
```

## Can I send the request again?

Yes, with `"shared": "erase"`. Without it, the answer stays the same.

## Related

- [Erasing one party's data](@/docs/http-api.md#erasing-one-party-s-data): what is erased.
- [Erase a party](@/docs/erase-party.md)
