+++
title = "undecryptable"
template = "problem.html"
[extra]
status = 422
problem_title = "The tenant's key does not open the encrypted vCon"
+++

## When

The vCon being stored is encrypted, the server's operator gave its tenant a decryption key in [`[decryption]`](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens), and the tenant's setting `encrypted_vcons` is not `refuse`, so the server opens the vCon to check the vCon inside. It did not open. The answer's `detail` says why:

- the body is not a JWE in the JSON serialization;
- no recipient is one this key opens: the vCon was encrypted for other keys, or with a key management algorithm other than `RSA-OAEP` and `RSA-OAEP-256`;
- its `enc` is not `A256CBC-HS512`;
- the ciphertext is not authentic under its content key: the tag, the ciphertext, the initialization vector or the protected header was changed;
- the plaintext is gzip that does not inflate, or inflates past the server's limit.

Nothing of the key or of the plaintext is in the answer or the log. A vCon that opens and whose vCon inside breaks a rule is refused with that rule's problem instead, such as [`uuid-mismatch`](@/problems/uuid-mismatch.md) when the `uuid` inside is not the one in the unprotected header, or [`bad-jwe`](@/problems/bad-jwe.md) when the vCon inside is not signed. Nothing is stored, and the refusal is recorded in the audit log.

## What to do

Encrypt the signed vCon for the tenant's public key, with `RSA-OAEP` or `RSA-OAEP-256` and `A256CBC-HS512`, and send it again unchanged. The tenant's administrator or the server's operator can tell you which public key that is.
