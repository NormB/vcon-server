+++
title = "no-form"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is in no vCon form"
areas = ["content"]
+++

## What happened {#when}

What you sent is a JSON object, and the server does not see a [vCon](@/docs/glossary.md#vcon) in it. A vCon comes in
one of three forms, and each is known by its members:

| Form | It has |
|---|---|
| plain | at least one of `parties`, `dialog`, `analysis`, `attachments`, `sessions`, `events` |
| signed | `payload` and `signatures` |
| encrypted | `ciphertext` and `recipients` |

This one has none of them:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c28", "created_at": "2026-12-27T12:00:00Z"}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The body is in no vCon form",
  "type": "https://vcon-server.com/problems/no-form"
}
```

## Check these, in this order {#what-to-do}

### 1. It is another document

A list of the names at the top shows it:

```sh
jq -c keys call.vcon
```

```text
["created_at","uuid","vcon"]
```

Often the vCon is one level down, for example in the answer of another service. Then send
that part: `jq .vcon answer.json`. Names count exactly: `Parties` is not `parties`.

### 2. It is a vCon with nothing in it yet

Give it an empty list of parties:

```sh
jq '.parties = []' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

### 3. It is signed or encrypted, in the short form

The short form is one line with dots in it, `xxxxx.yyyyy.zzzzz`. vCons use the JSON form.
Set your library to "JSON serialization, general".

## Can I send the request again?

Yes, when it is a vCon.

## Related

- [What is accepted](@/docs/storing-vcons.md#what-is-accepted)
- [`ambiguous-form`](@/problems/ambiguous-form.md): it has the members of two forms.
