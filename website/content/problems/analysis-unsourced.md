+++
title = "analysis-unsourced"
template = "problem.html"
[extra]
status = 422
problem_title = "An analysis entry does not name its dialog and vendor"
areas = ["content"]
needs = "a tenant that asks for the source of each analysis, <code>analysis_sources = require</code>"
before = '''
settings '{"analysis_sources": "require"}'
'''
after = '''
settings '{"analysis_sources": null}'
'''
+++

## What happened {#when}

An analysis is something that a program made from the conversation, such as a summary. Your
[tenant](@/docs/glossary.md#tenant) has the rule that each one says from what it was made, and by whose program. This one
does not. Nothing was stored.

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c5c",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0], "dialog": [0]}],
  "dialog": [{"type": "text", "start": "2026-12-27T12:00:00Z", "parties": 0,
              "mediatype": "text/plain", "encoding": "none", "body": "Where is order 4417?"}],
  "analysis": [{"type": "summary", "vendor": "Example Speech",
                "mediatype": "text/plain", "encoding": "none", "body": "Asks about an order."}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "An analysis entry does not name its dialog and vendor",
  "type": "https://vcon-server.com/problems/analysis-unsourced"
}
```

## What to do {#what-to-do}

1. Find the entries. This prints the numbers of those without a source or without a vendor:

   ```sh
   jq -c '[.analysis | to_entries[] | select((.value | has("dialog") or has("sessions") or has("attachment") or has("analysis") | not) or (.value.vendor // "") == "") | .key]' call.vcon
   ```

   ```text
   [0]
   ```

2. Give each its source: the number of the entry from which it was made, counted from 0, or a
   list of them. `dialog` is a recording or a text. In a [vCon](@/docs/glossary.md#vcon) of 0.5.0 it can also be
   `sessions`, `attachment` or another `analysis`.

   ```sh
   jq '.analysis[0].dialog = 0' call.vcon > repaired.vcon
   ```

3. If nothing is left and the answer stays the same, a number names an entry that is not there.

If your tenant does not need the rule, its administrator turns it off: `"analysis_sources":
"off"`, with `PUT /tenant/settings`.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @repaired.vcon
```

```text
201
```

## Can I send the request again?

Yes, with the source.

## Related

- [A source for each insight](@/docs/storing-vcons.md#a-source-for-each-insight)
- [`bad-analysis`](@/problems/bad-analysis.md): the rules of the format itself.
