+++
title = "bad-analysis"
template = "problem.html"
[extra]
status = 422
problem_title = "An analysis is not well formed"
areas = ["content"]
+++

## What happened {#when}

An analysis is something that a program made from the conversation, such as a transcript or
a summary. It has to say what it is and whose program made it. Something of this is missing.
Nothing was stored.

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c39",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "analysis": [{"type": "summary", "mediatype": "text/plain", "encoding": "none",
                "body": "The caller asks about an order."}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "An analysis has a string vendor.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/analysis/0/vendor",
  "rule": "4.7.8-vendor",
  "status": 422,
  "title": "An analysis is not well formed",
  "type": "https://vcon-server.com/problems/bad-analysis"
}
```

## What to do {#what-to-do}

`pointer` names the entry, counted from 0, and the member.

| Rule | What is wrong | Repair |
|---|---|---|
| `4.7.1-type` | no `type` | `"transcript"`, `"summary"`, `"translation"`, `"sentiment"`, `"report"` or `"tts"` |
| `4.7.8-vendor` | no `vendor` | the name of the company or the project whose program made it |
| `4.7-types` | `product`, `schema` or `filename` is not text | put it in quotes |
| `4.7.5-no-self` | `analysis` names the entry itself | name only the others from which this one was made |

## How to see that it is repaired

```sh
jq '.analysis[0].vendor = "Example Speech"' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when the analysis is right.

## Related

- [`analysis-unsourced`](@/problems/analysis-unsourced.md): the tenant asks for more than
  the format does.
- [Find the place in your vCon](@/problems/_index.md#find-the-place)
