+++
title = "bad-jws"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature lacks a member or has a malformed one"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> in which the signature itself is missing"
before = '''
signers
sign_it "$(small 50)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c50"}' "$(jq -cn --arg c "$(x5c signer)" '{x5c: [$c]}')" > repaired.vcon
jq -c 'del(.signatures[0].signature)' repaired.vcon > signed.vcon
'''
+++

## What happened {#when}

A [signed vCon](@/docs/glossary.md#signed-vcon) is a JSON object with the vCon, packed as text, and one or more signatures. One
of the signatures is not complete, or a part of it is not written as it must be. Nothing was
stored. The server has not looked yet whether the signature is right.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "A signature lacks a member or has a malformed one",
  "type": "https://vcon-server.com/problems/bad-jws"
}
```

## Look inside a signed vCon {#look-inside}

This prints what each signature has. `protected` is packed; here it is unpacked:

```sh
jq -c '.signatures[] | {has: keys, protected: (.protected // "" | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson?), header: (.header | keys?)}' signed.vcon
```

```text
{"has":["header","protected"],"protected":{"alg":"RS256","uuid":"01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c50"},"header":["x5c"]}
```

A complete one has three members:

| Member | What it is |
|---|---|
| `protected` | a JSON object, in base64url: how it was signed. It has `alg` at least |
| `header` | a JSON object: the certificate of the signer in `x5c`, or its address in `x5u` |
| `signature` | the signature, in base64url |

base64url is base64 with `-` for `+`, `_` for `/`, and no `=` at the end.

## Check these, in this order {#what-to-do}

1. **A member is missing.** In the example it is `signature`.
2. **`signatures` is not a list**, or is empty. One signature is a list too: `[{…}]`.
3. **A part is in plain base64.** Look for `+`, `/` or `=` in it.
4. **`alg` is empty,** or is not text.
5. **There are too many.** A vCon can have 16 signatures. The answer then has a `detail` with the
   number.
6. **The version.** In a vCon of 0.5.0, leave `protected` out if there is nothing in it. In one
   of 0.4.0 it must be there.

Do not repair the file by hand: a signature protects what is in it. Set your signing library to
"JWS, JSON serialization, general", and sign again.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, when it is signed again.

## Related

- [`missing-algorithm`](@/problems/missing-algorithm.md),
  [`missing-chain`](@/problems/missing-chain.md),
  [`bad-payload`](@/problems/bad-payload.md): other parts of a signed vCon.
- [`bad-signature`](@/problems/bad-signature.md): it is complete, and nobody that the server
  trusts signed it.
- [Every rule for signed vCons](@/docs/storing-vcons.md#the-members-and-headers-of-a-signed-or-encrypted-vcon)
