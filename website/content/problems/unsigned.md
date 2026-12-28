+++
title = "unsigned"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon is not signed"
areas = ["signed"]
needs = "a server that takes only signed vCons, <code>signatures.refuse_unsigned = true</code>"
before = '''
signers
vcon-server jwk signer-cert.pem | sudo tee /etc/vcon-server/trusted-keys.jwks >/dev/null
sudo chmod 644 /etc/vcon-server/trusted-keys.jwks
try_with '\n[signatures]\ntrusted_keys = "/etc/vcon-server/trusted-keys.jwks"\nrequire = true\nrefuse_unsigned = true\n'
small 58 > call.vcon
sign_it "$(small 58)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c58"}' "$(jq -cn --arg c "$(x5c signer)" '{x5c: [$c]}')" > signed.vcon
'''
after = '''
put_back
sudo rm /etc/vcon-server/trusted-keys.jwks
'''
+++

## What happened {#when}

The operator of this server decided that it takes only [vCons](@/docs/glossary.md#vcon) that somebody he trusts has signed.
This one has no signature. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "The server stores only vCons that a key it trusts has signed, and this one has no signature.",
  "status": 422,
  "title": "The vCon is not signed",
  "type": "https://vcon-server.com/problems/unsigned"
}
```

## Check these, in this order {#what-to-do}

### 1. The signed file is another one

Many programs write the [signed vCon](@/docs/glossary.md#signed-vcon) into a second file. A signed vCon begins with `payload` or
`signatures`:

```sh
jq -c keys signed.vcon
```

```text
["payload","signatures"]
```

### 2. The producer does not sign

Switch it on in the [producer](@/docs/glossary.md#producer), or sign before you send. Give the public key or the certificate of
the signer to the operator of the server: he puts it into the list of keys that he trusts.

### 3. The server should take unsigned vCons too

That is for the operator: he takes `refuse_unsigned` out of the configuration and restarts the
server. With `require = true` alone, vCons that are signed are still checked. See
[only signed vCons](@/docs/configuration.md#only-signed-vcons).

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon
```

```text
201
```

## Can I send the request again?

Yes, when it is signed.

## Related

- [`bad-signature`](@/problems/bad-signature.md): it is signed, by somebody the server does not
  know.
- [`encrypted-refused`](@/problems/encrypted-refused.md): an encrypted vCon, whose signature the
  server cannot see.
