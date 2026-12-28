+++
title = "bad-jwe"
template = "problem.html"
[extra]
status = 422
problem_title = "The encrypted vCon lacks a member or has a malformed one"
areas = ["signed"]
+++

## What happened {#when}

An [encrypted vCon](@/docs/glossary.md#encrypted-vcon) is a JSON object with the encrypted content and what a reader needs to open
it. One of these parts is missing, or is not written as it must be. Nothing was stored.

Here `iv` is missing. The parts are shortened, because the server cannot look into them anyway:

```sh
cat > encrypted.vcon <<'EOF'
{
  "unprotected": {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c59", "enc": "A256CBC-HS512"},
  "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "a2V5"}],
  "ciphertext": "Y29udGVudA",
  "tag": "dGFn"
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @encrypted.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The encrypted vCon lacks a member or has a malformed one",
  "type": "https://vcon-server.com/problems/bad-jwe"
}
```

## What to do {#what-to-do}

Compare the file with this list:

| Member | What it is |
|---|---|
| `unprotected` | an object, with the `uuid` of the vCon |
| `recipients` | a list with one object for each who may open it, at most 64. If there are more, the answer has a `detail` with the number |
| `encrypted_key` in a recipient | base64url, or empty |
| `header` in a recipient, if it is there | an object |
| `iv`, `ciphertext`, `tag` | base64url, and not empty |
| `protected`, if it is there | a JSON object with at least one member, in base64url |
| `aad`, if it is there | base64url |
| `alg` and `enc`, wherever they are | text, and not empty |

base64url is base64 with `-` for `+`, `_` for `/`, and no `=` at the end.

If all of this is right, two causes are left:

- **Your library writes the short form,** one line with dots in it, or the form for one
  recipient. Set it to "JWE, JSON serialization, general".
- **The vCon inside is not signed.** A vCon is signed first and then encrypted. The server sees
  this only if it has [the tenant's key](@/docs/storing-vcons.md#with-the-tenant-s-key).

## How to see that it is repaired

```sh
jq '.iv = "bm9uY2U"' encrypted.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

This says only that the form is right. Without the key, the server cannot say whether anybody can
open it.

## Can I send the request again?

Yes, when the form is right.

## Related

- [Encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons)
- [`missing-uuid`](@/problems/missing-uuid.md),
  [`missing-algorithm`](@/problems/missing-algorithm.md): the form is right, and a name is
  missing.
