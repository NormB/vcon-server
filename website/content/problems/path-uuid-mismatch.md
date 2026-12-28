+++
title = "path-uuid-mismatch"
template = "problem.html"
[extra]
status = 422
problem_title = "The body's uuid is not the one in the path"
areas = ["store"]
+++

## What happened {#when}

A `PUT` names a [vCon](@/docs/glossary.md#vcon) twice: in the address and in the member `uuid` of the vCon. The
two are different, so the server cannot know which one you mean. Nothing was
changed.

```sh
VCON='{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c18", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
curl -sS -X PUT "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c19" -H "Authorization: Bearer $KEY" \
  -H 'If-Match: "00000000000000000000000000000000"' -H "Content-Type: application/vcon" -d "$VCON" | jq .
```

```text
{
  "status": 422,
  "title": "The body's uuid is not the one in the path",
  "type": "https://vcon-server.com/problems/path-uuid-mismatch"
}
```

## What to do {#what-to-do}

Take the uuid for the address out of the vCon itself, and the two are always the
same:

```sh
UUID=$(echo "$VCON" | jq -r .uuid)
echo "$URL/vcons/$UUID"
```

```text
https://vcon.example.com:8443/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c18
```

If the vCon is new, use `POST /vcons`: its address has no uuid.

A vCon cannot get another uuid by a `PUT`. Store it with `POST` under the new uuid,
and delete the old one if it is not needed.

## Can I send the request again?

Yes, corrected.

## Related

- [`conflict`](@/problems/conflict.md)
- [`precondition-required`](@/problems/precondition-required.md)
