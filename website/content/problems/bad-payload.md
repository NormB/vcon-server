+++
title = "bad-payload"
template = "problem.html"
[extra]
status = 422
problem_title = "The signed payload cannot be read"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> in which something else than a vCon is signed"
before = '''
signers
CHAIN=$(jq -cn --arg c "$(x5c signer)" '{x5c: [$c]}')
sign_it "call.vcon" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c55"}' "$CHAIN" > signed.vcon
sign_it "$(small 55)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c55"}' "$CHAIN" > repaired.vcon
'''
+++

## What happened {#when}

`payload` of a [signed vCon](@/docs/glossary.md#signed-vcon) holds the vCon itself, packed in base64url. The server unpacked it
and found no vCon, or could not unpack it. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The signed payload cannot be read",
  "type": "https://vcon-server.com/problems/bad-payload"
}
```

## What to do {#what-to-do}

Unpack it and look:

```sh
jq -r '.payload | gsub("-"; "+") | gsub("_"; "/") | @base64d' signed.vcon
```

```text
call.vcon
```

| What you see | Cause |
|---|---|
| the name of a file, or a hash | the program signed that, and not the content of the file |
| a vCon in quotes, or base64 again | it was packed twice |
| an error of `jq` | it is not base64. Look at the program that packs it |
| a vCon that looks right | look for `+`, `/` or `=` in `payload`: it is plain base64 and has to be base64url |

Then sign again. The signature covers the payload, so you cannot replace it by hand.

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

- [`not-json`](@/problems/not-json.md): what was sent is not JSON at all.
- [`bad-jws`](@/problems/bad-jws.md#look-inside): how to look inside a signed vCon.
