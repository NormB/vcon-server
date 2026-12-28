+++
title = "uuid-mismatch"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature names another uuid"
areas = ["signed"]
needs = "a file <code>signed.vcon</code>, whose signature names another vCon"
before = '''
b64u() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
openssl req -x509 -newkey rsa:2048 -nodes -keyout signer.pem -out signer-cert.pem -days 2 -subj /CN=signer 2>/dev/null
PAYLOAD=$(printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c43", "created_at": "2026-12-27T12:00:00Z", "parties": []}' | b64u)
sign_for() {
  local head; head=$(printf '{"alg":"RS256","uuid":"%s"}' "$1" | b64u)
  jq -cn --arg p "$PAYLOAD" --arg h "$head" --arg u "$1" --arg c "$(openssl x509 -in signer-cert.pem -outform DER | openssl base64 -A)" \
    --arg s "$(printf '%s.%s' "$head" "$PAYLOAD" | openssl dgst -sha256 -sign signer.pem | b64u)" \
    '{payload: $p, signatures: [{protected: $h, header: {x5c: [$c]}, signature: $s}]}'
}
sign_for 01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2cee > signed.vcon
sign_for 01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c43 > signed-again.vcon
'''
+++

## What happened {#when}

A signature can say for which [vCon](@/docs/glossary.md#vcon) it was made, with the `uuid` of that vCon in its header.
This one names another vCon than the one it is attached to. Either the two were mixed up, or
somebody put them together. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "A signature names another uuid",
  "type": "https://vcon-server.com/problems/uuid-mismatch"
}
```

## What to do {#what-to-do}

1. Compare the two. This prints the uuid of the vCon, and then the one in each signature:

   ```sh
   jq -r 'def text: gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson;
     (.payload | text | .uuid), (.signatures[] | (.protected | text | .uuid) // .header.uuid)' signed.vcon
   ```

   ```text
   01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c43
   01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2cee
   ```

2. Let the [producer](@/docs/glossary.md#producer) sign this vCon again. The signature protects the uuid, so you cannot
   correct it by hand.

3. Look into the program that signs. The usual cause is a header that is made once and used
   for several vCons.

For an [encrypted vCon](@/docs/glossary.md#encrypted-vcon) the same answer means: the uuid outside, in `unprotected`, is not the
uuid of the vCon inside. The server sees this only if it has
[the tenant's key](@/docs/storing-vcons.md#with-the-tenant-s-key).

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed-again.vcon
```

```text
201
```

## Can I send the request again?

Yes, with a signature for this vCon.

## Related

- [`path-uuid-mismatch`](@/problems/path-uuid-mismatch.md): the uuid in the address is
  another.
- [Signatures and decryption](@/docs/storing-vcons.md#signatures-and-decryption)
