+++
title = "missing-algorithm"
template = "problem.html"
[extra]
status = 422
problem_title = "No header names alg or enc"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> whose signature does not say how it was made"
before = '''
signers
CHAIN=$(jq -cn --arg c "$(x5c signer)" '{x5c: [$c]}')
sign_it "$(small 52)" '{"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c52"}' "$CHAIN" > signed.vcon
sign_it "$(small 52)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c52"}' "$CHAIN" > repaired.vcon
'''
+++

## What happened {#when}

A signed or an [encrypted vCon](@/docs/glossary.md#encrypted-vcon) has to name the method with which it was made. This one does not,
so nobody could check or open it later. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "No header names alg or enc",
  "type": "https://vcon-server.com/problems/missing-algorithm"
}
```

## What to do {#what-to-do}

### The vCon is signed

Each signature needs `alg`. Put it into the protected header, which the signature covers. This
shows that it is not there:

```sh
jq -c '.signatures[] | (.protected | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson)' signed.vcon
```

```text
{"uuid":"01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c52"}
```

Sign the vCon again with a header such as `{"alg": "RS256", "uuid": "…"}`. To add `alg` by hand
does not help: the signature would then be wrong.

### The vCon is encrypted

It needs two names:

| Name | What it is | Where it can be |
|---|---|---|
| `enc` | how the content is encrypted, such as `A256CBC-HS512` | `protected` or `unprotected` |
| `alg` | how the key for it is encrypted, such as `RSA-OAEP` | `protected`, `unprotected`, or the `header` of **each** recipient |

`enc` in the `header` of a recipient does not count: it is the same for all of them.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, when it is signed or encrypted again.

## Related

- [`repeated-header-parameter`](@/problems/repeated-header-parameter.md): the name is there
  twice.
- [`bad-jwe`](@/problems/bad-jwe.md): what an encrypted vCon looks like.
