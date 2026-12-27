+++
title = "bad-jwe"
template = "problem.html"
[extra]
status = 422
problem_title = "The encrypted vCon lacks a member or has a malformed one"
+++

## When

In an encrypted vCon:

- `unprotected` is absent or is not an object;
- `iv`, `ciphertext` or `tag` is absent, empty, or not base64url without padding;
- `recipients` is not an array of one object or more, or has more than 64 (since 0.7.3; since 0.7.4 `detail` says how many there are and how many are taken);
- a recipient's `header` is not an object, or its `encrypted_key` is neither base64url nor the empty string;
- `protected` is not base64url of a JSON object with at least one member, or `aad` is not base64url;
- `alg` or `enc` is not a string, or is empty;
- the operator gave the tenant a decryption key (`[decryption]`), and the vCon inside, once opened, is not a signed vCon (section 6.3 of the draft: a vCon is signed, then encrypted).

## What to do

Send a JWE in general JSON serialization with the members of section 6.3 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/): `unprotected`, `recipients`, `iv`, `ciphertext` and `tag`.
