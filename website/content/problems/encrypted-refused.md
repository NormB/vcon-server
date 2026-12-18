+++
title = "encrypted-refused"
template = "problem.html"
[extra]
status = 422
problem_title = "The tenant does not store encrypted vCons"
+++

## When

The vCon being stored is in the encrypted (JWE) form, with `ciphertext` and `recipients`, and one of these holds:

- the tenant's setting `encrypted_vcons` is `refuse`;
- `encrypted_vcons` is unset or `auto`, the operator gave the tenant no decryption key (`[decryption]`), and a check that has to read the vCon is in force: the tenant's `analysis_sources`, `voice_metadata` or `url_fetch` is `require`, or the server's `signatures.require` is `true`.

Without a decryption key for the tenant the server cannot read an encrypted vCon. It cannot apply `analysis_sources`, `voice_metadata`, `url_fetch` or `signatures.require` to one, read its `critical` list, or check a lawful basis or a consent recorded inside it. A tenant or an operator that turned one of those checks on asked for it on every vCon stored, and an encrypted vCon stored unread would break that silently, so the server refuses it.

The answer says which it is. `unchecked` lists each setting in force that cannot be checked (`analysis_sources`, `voice_metadata`, `url_fetch`, `signatures.require`), and `detail` says the same in a sentence with the setting that overrides it. With `encrypted_vcons` at `refuse`, `unchecked` is empty and `detail` is `The tenant's setting encrypted_vcons is refuse.`

```json
{"type":"https://vcon-server.com/problems/encrypted-refused","title":"The tenant does not store encrypted vCons","status":422,"detail":"The server cannot read an encrypted vCon, so analysis_sources and signatures.require cannot be checked on it. To store it unchecked, set the tenant's setting encrypted_vcons to accept.","unchecked":["analysis_sources","signatures.require"]}
```

Nothing is stored, the refusal is recorded in the audit log, and it is counted in `vcon_encrypted_vcons_total{outcome="refused"}`. A tenant whose stored settings cannot be read is held to `refuse` until they are repaired.

## What to do

Send the vCon unsigned or signed, so that the server can check it. To store encrypted vCons unchecked all the same, a tenant administrator sets `encrypted_vcons` to `accept` with `PUT /tenant/settings` and the body `{"encrypted_vcons":"accept"}`: each one stored is then logged and counted as unchecked. See [administer a tenant with a key](@/docs/tenant-administration.md) and [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).
