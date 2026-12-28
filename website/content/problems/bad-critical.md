+++
title = "bad-critical"
template = "problem.html"
[extra]
status = 422
problem_title = "critical or must_support is not a list of names"
areas = ["content"]
+++

## What happened {#when}

`critical` lists the extensions that a reader must understand to use the [vCon](@/docs/glossary.md#vcon) at all.
Here it is not a list of names. Nothing was stored.

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c3e", "created_at": "2026-12-27T12:00:00Z", "parties": [], "critical": "example_crm"}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "critical or must_support is not a list of names",
  "type": "https://vcon-server.com/problems/bad-critical"
}
```

## What to do {#what-to-do}

In most vCons this member should not be there: take it out. It says "whoever does not know
this extension must refuse the vCon", and this server does that too.

```sh
jq 'del(.critical)' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

If you need it, write a list, also for one name, and list the name in `extensions` too:

```json
{
  "extensions": ["example_crm"],
  "critical": ["example_crm"]
}
```

`must_support` is the old name of `critical`. The same holds for it.

## Can I send the request again?

Yes, when it is a list or is gone.

## Related

- [`unsupported-extension`](@/problems/unsupported-extension.md): the next answer, if the
  server does not know the extension.
