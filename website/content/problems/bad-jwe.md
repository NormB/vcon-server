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
- `recipients` is not an array of one object or more;
- a recipient's `header` is not an object, or its `encrypted_key` is neither base64url nor the empty string;
- `protected` is not base64url of a JSON object with at least one member, or `aad` is not base64url;
- `alg` or `enc` is not a string, or is empty.

## What to do

Send a JWE in general JSON serialization with the members of section 6.3 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/): `unprotected`, `recipients`, `iv`, `ciphertext` and `tag`.
