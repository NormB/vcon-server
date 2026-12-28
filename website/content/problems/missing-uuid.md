+++
title = "missing-uuid"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon has no uuid"
areas = ["content", "signed"]
+++

## What happened {#when}

Each [vCon](@/docs/glossary.md#vcon) has an identifier of its own in the member `uuid`. The server files the vCon
under it, and this one has none. Nothing was stored.

```sh
printf '%s' '{"vcon": "0.5.0", "created_at": "2026-12-27T12:00:00Z", "parties": []}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The vCon has no uuid",
  "type": "https://vcon-server.com/problems/missing-uuid"
}
```

## Check these, in this order {#what-to-do}

### 1. It is a plain or a signed vCon

The program that makes the vCon has to give it a `uuid`.
[Make a version 8 uuid](@/docs/producers.md#make-a-version-8-uuid) has the code. Any other
version is stored too, with a warning.

```sh
jq '.uuid = "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2a"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

Make the uuid **once** and keep it with the call. If a program makes a new one for each
attempt, the same call is stored several times.

In a [signed vCon](@/docs/glossary.md#signed-vcon) the uuid has to be in the vCon before it is signed.

### 2. It is an encrypted vCon

The server cannot look inside. So the uuid must also be outside, in `unprotected`:

```json
{
  "unprotected": {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2a"},
  "protected": "…",
  "recipients": [{"encrypted_key": "…"}],
  "iv": "…",
  "ciphertext": "…",
  "tag": "…"
}
```

A `uuid` directly beside `ciphertext` does not count.

## Can I send the request again?

Yes, with a uuid.

## Related

- [`bad-uuid`](@/problems/bad-uuid.md): there is one, and it is not written as it must be.
- [Encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons)
