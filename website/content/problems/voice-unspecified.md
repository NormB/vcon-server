+++
title = "voice-unspecified"
template = "problem.html"
[extra]
status = 422
problem_title = "An audio recording does not name its codec and sampling rate"
areas = ["content"]
needs = "a tenant that asks for the technical data of each recording, <code>voice_metadata = require</code>"
before = '''
settings '{"voice_metadata": "require"}'
'''
after = '''
settings '{"voice_metadata": null}'
'''
+++

## What happened {#when}

Your [tenant](@/docs/glossary.md#tenant) has the rule that each audio recording says how it was recorded: with which codec,
and with how many samples a second. A program that later turns it into text needs this. One
recording does not say it. Nothing was stored.

```sh
cat > call.vcon <<EOF
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c5d",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0], "dialog": [0]}],
  "dialog": [{"type": "recording", "start": "2026-12-27T12:00:00Z", "parties": [0], "mediatype": "audio/ogg",
              "url": "https://files.example.com/call.ogg", "content_hash": "sha512-$(printf 'the recording' | openssl dgst -sha512 -binary | openssl base64 -A | tr '+/' '-_' | tr -d '=')"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "An audio recording does not name its codec and sampling rate",
  "type": "https://vcon-server.com/problems/voice-unspecified"
}
```

## What to do {#what-to-do}

1. Get the two values from the program that records, or from the file. `ffprobe call.ogg` prints
   them, for example `Audio: opus, 48000 Hz`.

2. Write them into the dialog as `voice_signal`. This is an extension, so its name has to be in
   `extensions` too:

   ```sh
   jq '.extensions = ["voice_signal"] | .dialog[0].voice_signal = {"codec": "opus", "sampling_rate_hz": 48000}' call.vcon > repaired.vcon
   ```

`codec` is text, and `sampling_rate_hz` a whole number above 0. Do this for each entry of
`dialog` with the type `recording` whose `mediatype` begins with `audio/`.

If your tenant does not need the rule, its administrator turns it off: `"voice_metadata":
"off"`, with `PUT /tenant/settings`.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, with the two values.

## Related

- [Voice signal and speaker](@/docs/voice-signal.md)
- [`bad-dialog`](@/problems/bad-dialog.md)
