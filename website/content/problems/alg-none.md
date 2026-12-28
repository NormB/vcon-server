+++
title = "alg-none"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature's alg is none"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> that says <code>none</code>"
before = '''
signers
CHAIN=$(jq -cn --arg c "$(x5c signer)" '{x5c: [$c]}')
sign_it "$(small 51)" '{"alg": "none", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c51"}' "$CHAIN" | jq -c '.signatures[0].signature = ""' > signed.vcon
sign_it "$(small 51)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c51"}' "$CHAIN" > repaired.vcon
'''
+++

## What happened {#when}

`alg` names the method with which a [vCon](@/docs/glossary.md#vcon) was signed, and here it is `none`. So it looks like a
[signed vCon](@/docs/glossary.md#signed-vcon), and nobody signed it. The vCon format does not allow that from version 0.5.0 on.
Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "A signature's alg is none",
  "type": "https://vcon-server.com/problems/alg-none"
}
```

## Check these, in this order {#what-to-do}

### 1. The program that signs has no key

Many libraries use `none` for tests, or when no key is set. Set the key, and as method `RS256`,
the one that the vCon draft recommends. Then sign again. This prints the method of each
signature:

```sh
jq -r '.signatures[] | (.protected | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson | .alg)' repaired.vcon
```

```text
RS256
```

### 2. It is not meant to be signed

Then send the vCon itself, without the packing around it:

```sh
jq -c '.payload | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson' signed.vcon
```

```text
{"vcon":"0.5.0","uuid":"01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c51","created_at":"2026-12-27T12:00:00Z","parties":[]}
```

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, when it is really signed, or not packed as signed.

## Related

- [`missing-algorithm`](@/problems/missing-algorithm.md): there is no `alg` at all.
- [`bad-jws`](@/problems/bad-jws.md#look-inside): how to look inside a signed vCon.
