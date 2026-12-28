+++
title = "immutable"
template = "problem.html"
[extra]
status = 409
problem_title = "A signed or encrypted vCon is not replaced"
areas = ["store", "erase", "signed"]
needs = "a tenant that has a signed vCon"
before = '''
openssl req -x509 -newkey rsa:2048 -nodes -keyout signer.key -out signer.pem -subj /CN=signer.example.com -days 2 2>/dev/null
b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
PROTECTED=$(printf '{"alg":"RS256"}' | b64url)
PAYLOAD=$(printf '{"vcon":"0.5.0","uuid":"01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1a","created_at":"2026-12-27T12:00:00Z","parties":[]}' | b64url)
SIGNATURE=$(printf '%s.%s' "$PROTECTED" "$PAYLOAD" | openssl dgst -sha256 -sign signer.key | b64url)
X5C=$(openssl x509 -in signer.pem -outform DER | openssl base64 -A)
printf '{"payload":"%s","signatures":[{"header":{"x5c":["%s"]},"protected":"%s","signature":"%s"}]}' "$PAYLOAD" "$X5C" "$PROTECTED" "$SIGNATURE" > signed.vcon
curl -sS -f "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon
'''
after = '''
rm signer.key
'''
+++

## What happened {#when}

The stored [vCon](@/docs/glossary.md#vcon) is signed or encrypted. A signature is proof that nobody changed the
content, so the server does not put another content in its place, and does not erase
a party from it. Nothing was changed.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1a
ETAG=$(curl -sS -o /dev/null -D - "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //p')
curl -sS -X PUT "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}" | jq .
```

```text
{
  "status": 409,
  "title": "A signed or encrypted vCon is not replaced",
  "type": "https://vcon-server.com/problems/immutable"
}
```

## What to do {#what-to-do}

See which form the stored vCon has. A signed one has `payload` and `signatures`, an
encrypted one has `ciphertext` and `recipients`:

```sh
curl -sS "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | jq -c keys
```

```text
["payload","signatures"]
```

Then:

- **You have a newer content:** store it as a new vCon with a uuid of its own. Its
  member `amended_from` names the old one, so that a reader finds the way.
- **A person asks for the data to be erased:** delete the whole vCon. A part of it
  cannot be taken out. See [erase a party's data](@/docs/erase-party.md).

## Can I send the request again?

It does no harm and does not help: the answer stays the same.

## Related

- [Signed vCons](@/docs/configuration.md#signed-vcons)
- [`conflict`](@/problems/conflict.md)
