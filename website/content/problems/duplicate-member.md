+++
title = "duplicate-member"
template = "problem.html"
[extra]
status = 422
problem_title = "An object repeats a member"
areas = ["content"]
+++

## What happened {#when}

Somewhere in the [vCon](@/docs/glossary.md#vcon), one object has two members of the same name. Programs do not
agree on which of the two counts, so two readers could see two different calls. The
server stored nothing.

Here one party has two telephone numbers under the same name:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c27", "created_at": "2026-12-27T12:00:00Z", "parties": [{"tel": "+15555550100", "tel": "+15555550101"}]}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "An object repeats a member",
  "type": "https://vcon-server.com/problems/duplicate-member"
}
```

## What to do {#what-to-do}

1. Find the name. The answer does not say it, because no error repeats your data.
   This prints each place that is there twice:

   ```sh
   jq -c --stream 'select(length == 2) | .[0]' call.vcon | sort | uniq -d
   ```

   ```text
   ["parties",0,"tel"]
   ```

   If it prints nothing, the name that is there twice holds an object or a list. Look at
   the program that writes the file.

2. Repair the program that wrote it. The usual cause is text that was put together by
   hand, or two steps that both add a member. A person with two numbers is two entries in
   `parties`.

Do not let `jq . call.vcon` repair it: it keeps the last one and drops the other.

## How to see that it is repaired

```sh
jq '.parties = [{"tel": "+15555550100"}, {"tel": "+15555550101"}]' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when it is repaired.

## Related

- [`not-json`](@/problems/not-json.md)
- [What is checked](@/docs/storing-vcons.md#what-is-checked)
