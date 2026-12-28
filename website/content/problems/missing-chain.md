+++
title = "missing-chain"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature has no x5c or x5u"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> without the certificate of the signer"
before = '''
signers
sign_it "$(small 53)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c53"}' '{"kid": "recorder-1"}' > signed.vcon
'''
+++

## What happened {#when}

The signature does not say who made it. A [signed vCon](@/docs/glossary.md#signed-vcon) has to carry the certificate of the
signer, or the address where it is, in the `header` of the signature. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "A signature has no x5c or x5u",
  "type": "https://vcon-server.com/problems/missing-chain"
}
```

## Check these, in this order {#what-to-do}

### 1. It is in the other header

`x5c` in `protected` alone does not count: the vCon draft asks for it in `header`. This prints
what is in `header`:

```sh
jq -c '.signatures[].header' signed.vcon
```

```text
{"kid":"recorder-1"}
```

`kid` is only a name for the key. It does not replace the certificate.

### 2. It is missing

`header` is not covered by the signature, so you can add it without signing again. `x5c` is a
list, and the certificate of the signer comes first, then those above it:

```sh
CERT=$(openssl x509 -in signer-cert.pem -outform DER | openssl base64 -A)
jq -c --arg cert "$CERT" '.signatures[0].header.x5c = [$cert]' signed.vcon > repaired.vcon
```

`signer-cert.pem` is the certificate of the key that signed. In place of `x5c` you can write
`"x5u": "https://…"`, the address of a file with the certificates.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, with the certificate.

## Related

- [`bad-chain`](@/problems/bad-chain.md): it is there, and not written as it must be.
- [`bad-jws`](@/problems/bad-jws.md#look-inside): how to look inside a signed vCon.
