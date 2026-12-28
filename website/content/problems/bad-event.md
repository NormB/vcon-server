+++
title = "bad-event"
template = "problem.html"
[extra]
status = 422
problem_title = "An event is not well formed"
areas = ["content"]
+++

## What happened {#when}

`events` lists what happened during a call: somebody joined, pressed a key or was
transferred. One event lacks a member that its type needs, or has one that belongs to
another type. Nothing was stored.

Here somebody pressed a key, and the event does not say which:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c31",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0, 1]}],
  "events": [{"type": "keydown", "time": "2026-12-27T12:00:10Z", "sessions": 0, "party": 0}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "button is present in a keydown or keyup event, and absent from every other event. Stricter reading: an event of an extension's type included.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/events/0/button",
  "rule": "4.3.8-button",
  "status": 422,
  "title": "An event is not well formed",
  "type": "https://vcon-server.com/problems/bad-event"
}
```

## What to do {#what-to-do}

`pointer` names the event, counted from 0, and the member that is missing or too much.
Compare the event with this table. Every event also has `type` and `time`:

| `type` | It has | It must not have |
|---|---|---|
| `join`, `drop`, `hold`, `unhold`, `mute`, `unmute` | `sessions`, `party` | `button`, `channel` and the members of a transfer |
| `keydown`, `keyup` | `sessions`, `party`, `button` as text, such as `"5"` | `channel` and the members of a transfer |
| `consultation-start` | `sessions` as one number, `party`, `transferee`, `transfer_target`, `consultation` | `button`, `target_session` |
| `blind-transfer` | `sessions` as one number, `party`, `transferee`, `transfer_target`, `target_session` | `button`, `consultation` |
| `consultative-transfer` | the members of both rows above | `button` |
| `transfer-abandoned` | `sessions` as one number, `party`, `transferee` | `button` |
| `channel-contributors` | `dialog`, which is a recording, and `channel` | `sessions`, `party` |

`party`, `sessions` and the like are numbers: they count the entries of `parties` and
`sessions` from 0.

## How to see that it is repaired

```sh
jq '.events[0].button = "5"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the event is right.

## Related

- [Find the place in your vCon](@/problems/_index.md#find-the-place)
- [`bad-index`](@/problems/bad-index.md): a number names an entry that is not there.
- [`bad-extensions`](@/problems/bad-extensions.md): a type of event that the draft does not
  have.
