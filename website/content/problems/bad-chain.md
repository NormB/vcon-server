+++
title = "bad-chain"
template = "problem.html"
[extra]
status = 422
problem_title = "An x5c or x5u is malformed"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> with the certificate as text and not in a list"
before = '''
signers
sign_it "$(small 54)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c54"}' "$(jq -cn --arg c "$(x5c signer)" '{x5c: $c}')" > signed.vcon
'''
+++

## What happened {#when}

The signature carries the certificate of the signer in `x5c`, or its address in `x5u`, and it
is not written as it must be. Nothing was stored. The server has looked at the form only, and
not at the certificate.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "An x5c or x5u is malformed",
  "type": "https://vcon-server.com/problems/bad-chain"
}
```

## Check these, in this order {#what-to-do}

### 1. x5c is not a list

One certificate is a list too:

```sh
jq -r '.signatures[].header.x5c | type' signed.vcon
```

```text
string
```

It has to be `array`. The member `header` is not covered by the signature, so you can repair it:

```sh
jq -c '.signatures[0].header.x5c |= [.]' signed.vcon > repaired.vcon
```

### 2. The text is not plain base64

Everything else in a [signed vCon](@/docs/glossary.md#signed-vcon) is base64url. `x5c` is the exception: here it is plain base64,
with `+`, `/` and `=`. This makes it from a file:

```sh
openssl x509 -in signer-cert.pem -outform DER | openssl base64 -A | cut -c 1-3
```

```text
MII
```

Here `cut` prints only the beginning, which is the same for most certificates. The lines
`-----BEGIN CERTIFICATE-----` and the line breaks do not belong in `x5c`.

### 3. x5u is not an address with https

`http://` and the path of a file are not taken.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, when the certificate is right.

## Related

- [`missing-chain`](@/problems/missing-chain.md)
- [`bad-jws`](@/problems/bad-jws.md#look-inside): how to look inside a signed vCon.
