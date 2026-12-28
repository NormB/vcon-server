+++
title = "bad-signature"
template = "problem.html"
[extra]
status = 422
problem_title = "No signature is by a trusted key"
areas = ["signed"]
needs = "a server that takes only signatures of keys it knows, <code>signatures.require = true</code>, and a file <code>signed.vcon</code> by somebody else"
before = '''
signers
vcon-server jwk signer-cert.pem | sudo tee /etc/vcon-server/trusted-keys.jwks >/dev/null
sudo chmod 644 /etc/vcon-server/trusted-keys.jwks
try_with '\n[signatures]\ntrusted_keys = "/etc/vcon-server/trusted-keys.jwks"\nrequire = true\n'
sign_it "$(small 57)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c57"}' "$(jq -cn --arg c "$(x5c stranger)" '{x5c: [$c]}')" stranger > signed.vcon
'''
after = '''
put_back
sudo rm /etc/vcon-server/trusted-keys.jwks
'''
+++

## What happened {#when}

The operator of the server gave it a list of public keys, and it takes only [signed vCons](@/docs/glossary.md#signed-vcon) that
one of these keys signed. None of the signatures of this vCon is one. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "detail": "The server requires a signature by a key it trusts: the signature is not by the trusted key it names.",
  "status": 422,
  "title": "No signature is by a trusted key",
  "type": "https://vcon-server.com/problems/bad-signature"
}
```

## Check these, in this order {#what-to-do}

`detail` says which it is.

### 1. "the signature is not by the trusted key it names"

Either the server does not know the signer, or the vCon was changed after it was signed. Compare
the names of the keys. This is the one that signed, taken from the certificate in the file:

```sh
jq -r '.signatures[0].header.x5c[0]' signed.vcon | openssl base64 -d -A | openssl x509 -inform DER -out from-file.pem
vcon-server jwk from-file.pem | jq -r '.keys[].kid'
```

```text
<name of the key>
```

And these are the ones that the server knows:

```sh
jq -r '.keys[].kid' /etc/vcon-server/trusted-keys.jwks
```

```text
<name of the key>
```

If the first is in the second list, the vCon was changed. Let the [producer](@/docs/glossary.md#producer) send it again as he
signed it. If it is not, and you trust the signer, the operator adds his certificate and
restarts the server. The file has to name all keys, the old ones too:

```sh
vcon-server jwk signer-cert.pem from-file.pem | sudo tee /etc/vcon-server/trusted-keys.jwks > /dev/null
sudo systemctl restart vcon-server
```

The certificate in the file proves nothing by itself: anybody can make one with any name. Get it
from the signer, or compare it with him by telephone.

### 2. "no trusted key has the signature's kid and algorithm"

The signature names its key with a `kid` that the server has under another name. The operator
gives the key this name: `vcon-server jwk --kid <name> certificate.pem`, for one file at a time.

### 3. "no signature names an algorithm that is checked"

The server checks `RS256`, `ES256`, `ES384`, `EdDSA`, `ML-DSA-44`, `ML-DSA-65` and `ML-DSA-87`,
or fewer if the operator set `signatures.algorithms`. Sign with one of them.

### 4. "the signature's crit names an extension that is not known here"

`crit` in a header says "whoever does not know this must refuse me". The server knows no such
extension. Leave `crit` out, and sign again.

### 5. Another text

The signed vCon is not complete, has more than 16 signatures, or names no key while the server
knows very many. Look at [what a signed vCon has](@/problems/bad-jws.md#look-inside), and let the
producer write the `kid` of the key into the signature.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --retry 10 --retry-delay 1 --retry-connrefused "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon 2>/dev/null
```

```text
201
```

## Can I send the request again?

Yes, after one of these. With the same file and the same keys the answer stays the same.

## Related

- [`unsigned`](@/problems/unsigned.md): there is no signature.
- [Signed vCons](@/docs/configuration.md#signed-vcons)
