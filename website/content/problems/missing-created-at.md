+++
title = "missing-created-at"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon has no created_at"
areas = ["content"]
+++

## What happened {#when}

Each [vCon](@/docs/glossary.md#vcon) says in the member `created_at` when it was made, and this one does not.
Nothing was stored.

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c2c", "parties": []}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The vCon has no created_at",
  "type": "https://vcon-server.com/problems/missing-created-at"
}
```

## What to do {#what-to-do}

Let the program that makes the vCon write the time, once, when it makes the vCon. That is
not the time of the call: the call has a `start` of its own in `sessions` or `dialog`.

`date` prints the time in the right form, and `jq` puts it in:

```sh
jq --arg now "$(date -u +%Y-%m-%dT%H:%M:%SZ)" '.created_at = $now' call.vcon > repaired.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

Keep the repaired file. If you write a new time for each attempt, the server sees another
vCon under the same uuid and answers [`conflict`](@/problems/conflict.md).

## Can I send the request again?

Yes, with `created_at`.

## Related

- [`bad-date`](@/problems/bad-date.md): the form of a date.
