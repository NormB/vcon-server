+++
title = "not-in-version"
template = "problem.html"
[extra]
status = 422
problem_title = "A member or a type is not of the vCon's version"
areas = ["content"]
+++

## What happened {#when}

The format changed between version 0.4.0 and 0.5.0: some members have another name now, and
some are in another place. This [vCon](@/docs/glossary.md#vcon) says that it is of one version and has a member of the
other. Nothing was stored.

Here the vCon says 0.5.0, and the dialog says who began the call, as in 0.4.0:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c3b",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0, 1], "dialog": [0]}],
  "dialog": [{"type": "text", "start": "2026-12-27T12:00:00Z", "parties": 0, "originator": 0,
              "mediatype": "text/plain", "encoding": "none", "body": "Hello"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "No originator in a dialog: 0.5.0 moved it to the session. Stricter reading: a removed name marks 0.4.0 syntax.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/dialog/0/originator",
  "rule": "4.5-removed-originator",
  "status": 422,
  "title": "A member or a type is not of the vCon's version",
  "type": "https://vcon-server.com/problems/not-in-version"
}
```

## Check these, in this order {#what-to-do}

### 1. The whole vCon is of 0.4.0

If it also has no `sessions`, only the number is wrong. Write `0.4.0` into the member
`vcon`, and send it again. On the server, the operator can print the same vCon in the form
of 0.5.0 with [`vcon-server convert`](@/docs/command-line.md).

### 2. The vCon is of 0.5.0, with something left over

`detail` says what became of it:

| In 0.4.0 | In 0.5.0 |
|---|---|
| `redacted`, `amended` | `redacted_from`, `amended_from` |
| `originator` in a dialog | `originator` in the session |
| `party_history` in a dialog | entries in `events` |
| a dialog of type `transfer`, with `transferee`, `transfer_target` and the like | an entry in `events`: `blind-transfer` or `consultative-transfer` |
| a dialog of type `recording-set`, `recordings`, `recording_set` | none; each recording is a dialog |
| `group` | none |

```sh
jq '.sessions[0].originator = .dialog[0].originator | del(.dialog[0].originator)' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

### 3. The vCon says 0.4.0 and has none of its four parts

A vCon of 0.4.0 has at least one of `parties`, `dialog`, `analysis` and `attachments`.
`"parties": []` is enough.

## Can I send the request again?

Yes, when the version and the members fit.

## Related

- [`bad-version`](@/problems/bad-version.md)
- [`missing-session`](@/problems/missing-session.md)
- [`bad-event`](@/problems/bad-event.md): the members of each type of event.
