+++
title = "voice-unspecified"
template = "problem.html"
[extra]
status = 422
problem_title = "An audio recording does not name its codec and sampling rate"
+++

## When

The tenant's setting `voice_metadata` is `require`, and the vCon being stored has a dialog that:

- has `type` `recording`;
- has a `mediatype` (or, where there is none, a `mimetype`) that starts with `audio/`;
- has no `voice_signal` object with a `codec` that is a string with something other than spaces in it and a `sampling_rate_hz` that is a positive whole number.

A vCon of 0.5.0 is also refused when a dialog has `voice_signal` and the vCon's `extensions` does not list `voice_signal`: core-05 (section 4.1.3) requires a vCon to list each extension whose parameters it uses.

A signed vCon is checked on the vCon it signs. An encrypted vCon is checked on the vCon inside when the server's operator gave the tenant a decryption key (`[decryption]`) and `encrypted_vcons` is not `refuse`. Without such a key the server cannot read it: it is refused with [`encrypted-refused`](@/problems/encrypted-refused.md) instead, unless the tenant's `encrypted_vcons` is `accept`. Nothing is stored, and the refusal is recorded in the audit log.

## What to do

Give each audio recording the codec and sampling rate it was recorded with, as `voice_signal`, such as `{"codec": "opus", "sampling_rate_hz": 48000}`, and send the vCon again; the convention is in [voice signal and speaker](@/docs/voice-signal.md). To store recordings without them, ask the tenant's administrator to set `voice_metadata` to `off`; see [administer a tenant with a key](@/docs/tenant-administration.md).
