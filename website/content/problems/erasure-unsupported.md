+++
title = "erasure-unsupported"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon cannot be rewritten: it is amended or is not one JSON object"
areas = ["erase"]
needs = "a stored vCon that is an amended version of another one"
before = '''
small 69 | jq -c '.parties = [{"tel": "+15555550100"}] | .amended_from = {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c6a"}' | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @-
'''
+++

## What happened {#when}

To erase one person, the server writes a new version of the [vCon](@/docs/glossary.md#vcon) without him, and marks it as
redacted, with the member `redacted_from`. This vCon says already that it is an addition to
another one, with `amended_from`. The format does not allow both. Nothing was erased.

```sh
VCON="$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c69"
ETAG=$(curl -sS -o /dev/null -D - "$VCON" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //ip')
curl -sS "$VCON/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" -H "Content-Type: application/json" -d '{"party": 0}' | jq .
```

```text
{
  "status": 422,
  "title": "The vCon cannot be rewritten: it is amended or is not one JSON object",
  "type": "https://vcon-server.com/problems/erasure-unsupported"
}
```

In a vCon of 0.4.0 the two members are called `redacted` and `amended`.

## What to do {#what-to-do}

Choose one:

- **Delete the vCon as a whole.** Everything in it is gone, for the other people too:
  [delete](@/docs/http-api.md).
- **Take the member out, and then erase.** The vCon then no longer says to which one it was an
  addition. Write that down first if you need it:

  ```sh
  curl -sS "$VCON" -H "Authorization: Bearer $KEY" | jq -c .amended_from
  curl -sS "$VCON" -H "Authorization: Bearer $KEY" | jq 'del(.amended_from)' > plain.vcon
  ETAG=$(curl -sS -o /dev/null -D - -X PUT "$VCON" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" \
    -H "Content-Type: application/vcon" --data-binary @plain.vcon | tr -d '\r' | sed -n 's/^etag: //ip')
  ```

  ```text
  {"uuid":"01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c6a"}
  ```

Look at the vCon that `amended_from` names, too. It probably holds something about the same
person.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$VCON/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" -H "Content-Type: application/json" -d '{"party": 0}'
```

```text
200
```

## Can I send the request again?

Yes, after the member is taken out.

## Related

- [`immutable`](@/problems/immutable.md): the vCon is signed or encrypted, so nobody can change
  it.
- [Erase a party](@/docs/erase-party.md)
