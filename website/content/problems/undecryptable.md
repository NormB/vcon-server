+++
title = "undecryptable"
template = "problem.html"
[extra]
status = 422
problem_title = "The tenant's key does not open the encrypted vCon"
areas = ["signed"]
needs = "a server that has a key of the tenant, and a file <code>encrypted.vcon</code> for another key"
before = '''
sudo install -d -m 700 -o vcon -g vcon /etc/vcon-server/decryption
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out tenant.pem 2>/dev/null
sudo install -m 600 -o vcon -g vcon tenant.pem "/etc/vcon-server/decryption/$TENANT.pem"
try_with '\n[decryption]\nkey_dir = "/etc/vcon-server/decryption"\n'
random() { head -c "$1" /dev/urandom | b64u; }
jq -n --arg p "$(printf '{"alg":"RSA-OAEP","enc":"A256CBC-HS512"}' | b64u)" --arg k "$(random 256)" --arg i "$(random 16)" --arg c "$(random 64)" --arg t "$(random 32)" \
  '{unprotected: {uuid: "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c5b"}, protected: $p, recipients: [{encrypted_key: $k}], iv: $i, ciphertext: $c, tag: $t}' > encrypted.vcon
'''
after = '''
put_back
sudo rm -r /etc/vcon-server/decryption
'''
+++

## What happened {#when}

The operator gave the server a private key of your [tenant](@/docs/glossary.md#tenant), so that it can open [encrypted vCons](@/docs/glossary.md#encrypted-vcon)
and check them. This one does not open with it. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @encrypted.vcon | jq .
```

```text
{
  "detail": "The operator gave the tenant a decryption key, and the encrypted vCon was not opened with it: no recipient is one this key opens.",
  "status": 422,
  "title": "The tenant's key does not open the encrypted vCon",
  "type": "https://vcon-server.com/problems/undecryptable"
}
```

## Check these, in this order {#what-to-do}

The end of `detail` says which it is.

### 1. "no recipient is one this key opens"

The vCon was encrypted for another key, or in a way that the server does not know. Compare the
public key that the [producer](@/docs/glossary.md#producer) uses with the one that belongs to the key of the server. The
operator prints it with:

```sh
sudo openssl pkey -in "/etc/vcon-server/decryption/$TENANT.pem" -pubout | head -n 1
```

```text
-----BEGIN PUBLIC KEY-----
```

If they are the same, look at `alg`: the server takes `RSA-OAEP` and `RSA-OAEP-256`.

### 2. "its enc is not one this reader decrypts"

`enc` has to be `A256CBC-HS512`.

### 3. "the ciphertext is not authentic under its content key"

Something was changed after the vCon was encrypted, or was not copied completely. Send the file
again as the producer made it.

### 4. "its crit …"

`crit` in a header says "whoever does not know this must refuse me". Leave it out, and encrypt
again.

### 5. "the plaintext …"

It opens, and what is inside is compressed with `gzip` and broken, or too large after it is
unpacked.

### 6. It names a number

The vCon has more than 64 recipients, or `crit` more than 16 names. Encrypt it for fewer.

## How to see that it is repaired

The answer is `201`. It can also be the page of another error: the server then opened the vCon,
and something inside is wrong.

## Can I send the request again?

Yes, when it is encrypted for this key.

## Related

- [Encrypted vCons that a tenant's key opens](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens)
- [`encrypted-refused`](@/problems/encrypted-refused.md)
