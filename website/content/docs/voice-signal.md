+++
title = "Voice signal and speaker"
description = "How to record, in a vCon, the codec and sampling rate of an audio recording and who spoke, apart from the line the call came in on, and the tenant setting that refuses a recording that does not say."
weight = 57

[extra]
group = "concepts"
recording_law = true
+++

"When Voice Becomes Memory" (vCon Foundation, version 1.55) says two things
about a voice recording that a vCon should keep. Section 5 says the
fidelity of the captured signal, which HD Voice improves, shapes what a
model can later hear in it: a recording kept at 8 kHz holds less than one
kept at 16 kHz, whatever is run over it afterwards. Section 9.4 says to
separate *speaker identity* from *channel identity*, "don't trust Caller
ID": the number a call came from names a line, not the person talking on it.

The vCon draft this server follows has no field for either. This page gives
a convention, built from what the draft allows, for recording both, and
says what the server checks of it: nothing unless a tenant turns on
`voice_metadata`, and then only the codec and the sampling rate.

## What the draft gives, and what it does not

The server follows
[draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/)
(see [Standards](@/standards.md)). Of it:

- A `dialog` of type `recording` has a `mediatype`, which the draft says
  SHOULD be one of `audio/x-wav`, `audio/x-mp3`, `audio/x-mp4`, `audio/ogg`,
  `video/x-mp4` and `video/ogg`. That names the file's container. It does
  not give the codec, and a WAV or an Ogg file can hold audio at any rate.
- A dialog's `parties` lists, for each channel of a multi-channel recording
  (a single value for one channel), the indices of the parties heard on it;
  `originator` names who began the dialog. A party has `tel`, `sip`,
  `mailto`, `did`, `name`, `uuid`, `type` (`person`, `bot` or
  `organization`) and others, which say how a participant was reached or
  what the operator knows of them. None of them says whether the voice on
  the channel is the person the address belongs to.
- The draft defines no field for a codec, a sampling rate or a speaker. Its
  one place for what it does not define is its extension mechanism
  (section 2.5): an extension may add parameters at any level of the
  schema, names its parameters in snake case, is named by a token in the
  vCon's `extensions` list, and should be *compatible*, so that a reader
  that does not know it can ignore it; only an incompatible one goes in
  `critical`. The draft's registry of extension names (section 6.4) holds no
  names yet.
- The draft has no `meta` object on a dialog or a party to put such data in.

So the convention below is an extension in the draft's sense. It is the
project's own and is not registered with IANA; nothing outside this server
reads it.

## The convention

The extension's name is `voice_signal`. A vCon that uses it lists the name
in its top-level `extensions` array, as the draft asks of any parameter it
does not define, and never in `critical`: a reader that ignores it loses
nothing it needs to read the vCon.

### The capture signal of a recording

On a `recording` dialog with an `audio/*` `mediatype`, add a member
`voice_signal`, an object:

| Member | Value | Meaning |
|---|---|---|
| `codec` | a non-empty string | the codec that coded the audio of this recording, named as the system that made it names it: `AMR-WB`, `opus`, `PCMU`, `G.722`, `PCM` |
| `sampling_rate_hz` | a positive whole number | the samples per second of that audio: `8000`, `16000`, `48000` |
| `channels` | a positive whole number, optional | the number of audio channels in the recording; for a multi-channel recording, the length of the dialog's `parties` array |

It describes the recording as stored, the file the dialog holds or points
to, because that is what a later model is given. A call carried in a wideband
codec and then recorded as 8 kHz audio is an 8 kHz recording, and says so;
`voice_signal` neither claims nor hides what the call was carried in.

```json
{
  "extensions": ["voice_signal"],
  "dialog": [
    {
      "type": "recording",
      "mediatype": "audio/ogg",
      "url": "https://recordings.example.test/call-1.ogg",
      "parties": [0, 1],
      "voice_signal": {
        "codec": "opus",
        "sampling_rate_hz": 48000,
        "channels": 2
      }
    }
  ]
}
```

A video recording may carry the entry too; the setting below does not ask
for it.

### Who spoke, apart from the line

A party built from a call's signalling holds the *channel*: `tel`, `sip`,
`stir`, a display `name` from caller ID, the `did` called. Treat all of those
as the line. They tell where the call came from and say nothing about the
person speaking: a number can be shared by a household or an office, be
forwarded, be spoofed, or be a trunk used by many.

Record the person in a separate member of the party, `voice_speaker`, an
object of the same extension:

| Member | Value | Meaning |
|---|---|---|
| `id` | a non-empty string | an identifier of the person that the operator assigns, such as an account or employee id. It is never a `tel`, `sip`, `mailto` or `did` value |
| `basis` | a string | how the operator established it: `login`, `voiceprint`, `agent-declared`, or another word of the operator's; the server gives it no meaning |

```json
{
  "parties": [
    { "tel": "+12125550100", "type": "person", "voice_speaker": { "id": "acct-7731", "basis": "login" } },
    { "tel": "+12125550101", "type": "person" }
  ]
}
```

Here the first party was reached on `+12125550100`, and the operator knows from
a login that account `acct-7731` was the speaker. The second party has no
`voice_speaker`: that speaker is not known, and a reader treats it as
unknown. It does not conclude that the person who owns `+12125550101` spoke.
Two people on one channel are two parties, both listed for that channel in
the dialog's `parties`, each with its own `voice_speaker` if known.

The server never infers a speaker, and never fills `voice_speaker` from a
`tel`, `sip` or other address. It does not read the audio.

## What the server checks

By default, nothing: a tenant that sets nothing stores audio recordings as
before. A tenant administrator can set `voice_metadata` to `require` with
`PUT /tenant/settings` (it is `off` while unset; see
[the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)).
Then a vCon sent to `POST /vcons`, `PUT /vcons/{uuid}` or the MCP tools
`vcon_store` and `vcon_replace` is refused with
[`voice-unspecified`](@/problems/voice-unspecified.md) (422) if it has a
dialog that:

- has `type` `recording`, and
- has a `mediatype` (or `mimetype`, the name older vCons use, where there is
  no `mediatype`) that starts with `audio/`, in any case and with or
  without parameters such as `; codecs=opus`, and
- lacks a `voice_signal` object with a `codec` that is a string with
  something other than spaces in it and a `sampling_rate_hz` that is a
  positive whole number.

The refusal is recorded in the audit log, nothing is stored, and the problem
names no dialog and repeats no part of the body. A vCon with no such dialog
passes.

The limits, plainly:

- **The speaker is a convention only.** The server does not check
  `voice_speaker`, nor that a party's address and speaker differ. No test of
  the vCon can tell whether `acct-7731` is the person who spoke, and a
  check that only caught an id copied from a `tel` would be dodged by
  writing the number another way. So the speaker half of the convention is
  documentation, and a vCon that conflates the two is stored.
- **A claim, not a measurement.** The server does not open the audio. It
  checks that the codec and rate are written down, not that the file has
  them.
- Only the two members are checked: `channels` and the shape of anything
  else in `voice_signal` are not.
- **A vCon of 0.5.0 lists the extension.** Core-05 (section 4.1.3) says
  `extensions` "MUST contain the list of names of all vCon extensions which
  define any parameters" the vCon uses. So while `voice_metadata` is
  `require`, a vCon of 0.5.0 in which a dialog has `voice_signal` is
  refused with `voice-unspecified` unless its `extensions` lists
  `voice_signal`. A vCon of 0.4.0 is not asked for the entry, and neither
  is a vCon whose only member of the convention is a party's
  `voice_speaker`, which the server does not read.
- A recording whose `mediatype` is absent (the draft allows that for a file
  that a `url` points to, whose type is then in the HTTP header), a `video`
  recording and a `recording-set` are not asked for the entry.
- The check is on storing only. A vCon already stored is not touched, and a
  change of the setting is in force at once on the server that took it and
  within about 10 seconds on another server that shares the registry.
- A signed vCon is checked on the vCon inside its innermost signature, which
  is read and not verified. An encrypted vCon cannot be read without its key,
  so it cannot be checked: it is refused with
  [`encrypted-refused`](@/problems/encrypted-refused.md), unless the
  tenant's `encrypted_vcons` is `accept`, which stores it unchecked (see
  [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons)).
- If both `voice_metadata` and `analysis_sources` are `require`, a vCon that
  fails both is refused with
  [`analysis-unsourced`](@/problems/analysis-unsourced.md).
- A tenant whose stored settings cannot be read is held to `require`, as it
  is for `analysis_sources`.
- The masked view, the summary and the reveals are as they were: they show
  and hide what they did before.

The `vcon` crate gives the check as `vcon::read::voice`.
