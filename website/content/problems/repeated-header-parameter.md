+++
title = "repeated-header-parameter"
template = "problem.html"
[extra]
status = 422
problem_title = "A header parameter is in two headers"
areas = ["signed"]
needs = "a file <code>signed.vcon</code> with <code>alg</code> in both headers"
before = '''
signers
CHAIN=$(jq -cn --arg c "$(x5c signer)" '{alg: "RS256", x5c: [$c]}')
sign_it "$(small 56)" '{"alg": "RS256", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c56"}' "$CHAIN" > signed.vcon
'''
+++

## What happened {#when}

A signature has two headers: `protected`, which it covers, and `header`, which it does not. The
same name is in both. If the two values differed, nobody would know which one counts, so the
format does not allow it. Nothing was stored.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @signed.vcon | jq .
```

```text
{
  "status": 422,
  "title": "A header parameter is in two headers",
  "type": "https://vcon-server.com/problems/repeated-header-parameter"
}
```

## What to do {#what-to-do}

1. Find the name. This prints what is in both:

   ```sh
   jq -c '.signatures[] | (.protected | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson | keys) as $covered | .header | keys | map(select(. as $k | $covered | index($k)))' signed.vcon
   ```

   ```text
   ["alg"]
   ```

2. Take it out of `header`. The signature stays right, because it does not cover that part:

   ```sh
   jq -c 'del(.signatures[0].header.alg)' signed.vcon > repaired.vcon
   ```

3. Change the program, so that it writes each name once. `x5c` belongs in `header`, everything
   else in `protected`.

In an [encrypted vCon](@/docs/glossary.md#encrypted-vcon) a name can be in one of `protected`, `unprotected` and the `header` of a
recipient. Two recipients may each have the same name in their own `header`. Here you have to
encrypt again.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, when each name is there once.

## Related

- [`duplicate-member`](@/problems/duplicate-member.md): one object has a name twice.
- [`missing-algorithm`](@/problems/missing-algorithm.md)
