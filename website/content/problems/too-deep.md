+++
title = "too-deep"
template = "problem.html"
[extra]
status = 422
problem_title = "The body nests too deeply"
areas = ["content", "signed"]
+++

## What happened {#when}

Lists and objects can be inside each other, and here there are too many levels: more than
64. Or the [vCon](@/docs/glossary.md#vcon) was signed again and again, and there are more than 64 signed layers. Such
content can be made to stop a program, so the limit is fixed. Nothing was stored.

This one has 70 lists, each inside the other:

```sh
jq -cn '{vcon: "0.5.0", uuid: "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c40", created_at: "2026-12-27T12:00:00Z", parties: [], extensions: ["example"], tree: (reduce range(70) as $i (0; [.]))}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The body nests too deeply",
  "type": "https://vcon-server.com/problems/too-deep"
}
```

## What to do {#what-to-do}

### The vCon is plain

A usual vCon has about five levels. This prints how many this one has, and where the
deepest place is:

```sh
jq -c '[paths] | max_by(length) | {levels: length, begins: .[:3]}' call.vcon
```

```text
{"levels":71,"begins":["tree",0,0]}
```

The usual cause is a program that puts a result into itself, over and over. If the deep
part is really data of yours, put it into the vCon as text, or as a file at a `url`.

### The vCon is signed

Each time that somebody signs it for the archive, one layer comes around it. Check the
signatures, take out the innermost vCon, and sign that one new.

## How to see that it is repaired

```sh
jq 'del(.tree, .extensions)' call.vcon | curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @-
```

```text
201
```

## Can I send the request again?

Yes, when it has fewer levels.

## Related

- [Fixed limits](@/docs/configuration.md#fixed-limits)
- [`too-large`](@/problems/too-large.md)
