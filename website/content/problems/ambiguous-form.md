+++
title = "ambiguous-form"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is in more than one vCon form"
areas = ["content"]
+++

## What happened {#when}

A [vCon](@/docs/glossary.md#vcon) is plain, signed or encrypted, and what you sent has the members of two of these.
The server does not guess which one you mean. Nothing was stored.

Here a [signed vCon](@/docs/glossary.md#signed-vcon) still has the list of parties beside the signature:

```sh
printf '%s' '{"payload": "e30", "signatures": [], "parties": [{"tel": "+15555550100"}]}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The body is in more than one vCon form",
  "type": "https://vcon-server.com/problems/ambiguous-form"
}
```

## What to do {#what-to-do}

See which members are there:

```sh
jq -c keys call.vcon
```

```text
["parties","payload","signatures"]
```

| Form | Its members | What must not be beside them |
|---|---|---|
| signed | `payload`, `signatures` | `parties`, `dialog` and the like: they are inside `payload` |
| encrypted | `ciphertext`, `recipients`, and what belongs to them | the same |

The usual cause is a program that adds the signature to the vCon. It has to make a new
object that holds only the signed form.

A vCon that is to be signed **and** encrypted is signed first. The whole signed object is
then what is encrypted.

## Can I send the request again?

Yes, when it is in one form.

## Related

- [What is accepted](@/docs/storing-vcons.md#what-is-accepted)
- [`no-form`](@/problems/no-form.md)
- [`bad-jws`](@/problems/bad-jws.md): what a signed vCon looks like.
