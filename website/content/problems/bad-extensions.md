+++
title = "bad-extensions"
template = "problem.html"
[extra]
status = 422
problem_title = "extensions does not list what the vCon uses"
areas = ["content"]
+++

## What happened {#when}

The [vCon](@/docs/glossary.md#vcon) has a member or a value that the format does not define. That is allowed: it is an
extension. But the vCon has to say so, in the list `extensions`, so that a reader knows
that there is something it may not understand. Nothing was stored.

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c3a", "created_at": "2026-12-27T12:00:00Z", "parties": [{"tel": "+15555550100", "customer_id": "4417"}]}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "extensions names an extension when an object of the vCon has a member no draft defines, at any level. Stricter reading: the member could be of any extension, so extensions must list one; which it is cannot be told.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/parties/0",
  "rule": "4.1.3-members",
  "status": 422,
  "title": "extensions does not list what the vCon uses",
  "type": "https://vcon-server.com/problems/bad-extensions"
}
```

## Check these, in this order {#what-to-do}

### 1. The name is a mistake

`pointer` says in which object it is, and not the name, because no error repeats your data.
An empty `pointer` means the vCon itself. Print the names in that object:

```sh
jq -c '.parties[0] | keys' call.vcon
```

```text
["customer_id","tel"]
```

Capital letters count: `Name` and `mediaType` are not members of the format.

### 2. The member is your own

Give your extension a name and list it:

```sh
jq '.extensions = ["example_crm"]' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

### 3. The rule is another one

| Rule | What is wrong | Repair |
|---|---|---|
| `2.5-member-name` | a member of your own has a capital letter, such as `customerId` | `customer_id` |
| `4.1.3-present` | a `type`, a `disposition` or an `encoding` is not one of the format, such as `"type": "fax"` | list the extension that defines it, or use a value of the format |
| `4.1.3-type` | `extensions` is not a list of texts | `["example_crm"]` |
| `4.1.3-critical-subset` | a name is in `critical` and not in `extensions` | put it into both |
| `4.1.3-names` | a name has a space, or is there twice with other capital letters | one word, such as `example_crm`, once |

### 4. You cannot change the program

A [tenant](@/docs/glossary.md#tenant) can take members that are not listed, with a warning. Set `unlisted_members` to
`accept`: see
[members no draft defines](@/docs/storing-vcons.md#members-no-draft-defines). This helps
for `4.1.3-members` and `2.5-member-name` only.

## Can I send the request again?

Yes, when the list is right.

## Related

- [`unsupported-extension`](@/problems/unsupported-extension.md): the extension is listed,
  and marked as one that each reader must understand.
- [`not-in-version`](@/problems/not-in-version.md)
