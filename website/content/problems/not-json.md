+++
title = "not-json"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is not one JSON object"
areas = ["content"]
+++

## What happened {#when}

The server could not read what you sent as JSON, or it was JSON and not one object. A
[vCon](@/docs/glossary.md#vcon) is exactly one object: it begins with `{` and ends with `}`. Nothing was stored.

Here a comma is left over before the last bracket:

```sh
printf '%s' '{"vcon": "0.5.0", "parties": [],}' > call.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "status": 422,
  "title": "The body is not one JSON object",
  "type": "https://vcon-server.com/problems/not-json"
}
```

## Check these, in this order {#what-to-do}

### 1. The name of the file was sent, and not the file

`curl` needs an `@` before the name: `--data-binary @call.vcon`.

### 2. The file is not JSON

This prints the line and the column of the first fault, and nothing if there is none:

```sh
jq empty call.vcon || true
```

```text
jq: parse error: Expected another key-value pair at line 1, column 33
```

| Fault | Right |
|---|---|
| `'parties'` | `"parties"` |
| `[1, 2,]` | `[1, 2]` |
| `None`, `True`, `undefined` | `null`, `true`; leave the member out |
| the file is empty, or a web page with an error | look at how the file was made |

In a program, use its JSON library. Do not put the text together by hand.

### 3. There is more than one vCon in the file

`jq` takes such a file without a complaint. This counts:

```sh
printf '%s\n' '{"vcon": "0.5.0"}' '{"vcon": "0.5.0"}' > calls.jsonl
jq -s length calls.jsonl
```

```text
2
```

Send each vCon in a request of its own. A list, `[{...}, {...}]`, is not taken either.

### 4. The text is not UTF-8

This often comes from Windows. The command ends with `good` if the file is UTF-8:

```sh
iconv -f UTF-8 -t UTF-8 call.vcon > /dev/null && echo good
```

```text
good
```

If not, convert it: `iconv -f WINDOWS-1252 -t UTF-8 call.vcon > call-utf8.vcon`. A byte
order mark at the beginning (the bytes `EF BB BF`) has to go too:
`sed -i '1s/^\xEF\xBB\xBF//' call.vcon`.

## Can I send the request again?

Yes, when the file is right.

## Related

- [`duplicate-member`](@/problems/duplicate-member.md): it is JSON, and a name is there
  twice.
- [`no-form`](@/problems/no-form.md): it is one object, and not a vCon.
