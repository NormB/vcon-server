+++
title = "bad-version"
template = "problem.html"
[extra]
status = 422
problem_title = "The vcon member is missing, or is neither 0.4.0 nor 0.5.0"
areas = ["content"]
+++

## What happened {#when}

The member `vcon` says in which version of the format a [vCon](@/docs/glossary.md#vcon) is written. The server knows
two, `"0.4.0"` and `"0.5.0"`. Here it is another, or it is missing. Nothing was stored.

```sh
printf '%s' '{"vcon": "0.3.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2d", "created_at": "2026-12-27T12:00:00Z", "parties": []}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "vcon is the string \"0.5.0\".",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/vcon",
  "rule": "4.1.1-value",
  "status": 422,
  "title": "The vcon member is missing, or is neither 0.4.0 nor 0.5.0",
  "type": "https://vcon-server.com/problems/bad-version"
}
```

It is not the version of vcon-server or of your own program.

## Check these, in this order {#what-to-do}

### 1. You write the program that makes the vCon

Write `"vcon": "0.5.0"`, as text and with all three numbers. `0.5` and `"0.5"` are not
taken. The rest of the vCon must then be as 0.5.0 has it; for a vCon as small as this one
nothing else changes:

```sh
jq '.vcon = "0.5.0"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

### 2. The vCon is from an older program

If it has a dialog and no `sessions`, it is most likely in the form of 0.4.0. Try that
version. The next answer says what else is different, if anything is.

### 3. The member is missing, and you cannot change the program

A [tenant](@/docs/glossary.md#tenant) can take such vCons, with a warning. This needs a key with the [scope](@/docs/glossary.md#scope)
`tenant_admin`:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"unversioned_vcons": "accept"}' | jq -r .unversioned_vcons
```

```text
accept
```

Undo it with `null` in place of `"accept"`:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"unversioned_vcons": null}' | jq -r .unversioned_vcons
```

```text
refuse
```

## Can I send the request again?

Yes, when the version is right.

## Related

- [`not-in-version`](@/problems/not-in-version.md): the version is known, and something in
  the vCon belongs to the other one.
- [The rules of the vCon's draft](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft)
