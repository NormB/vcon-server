+++
title = "bad-path-uuid"
template = "problem.html"
[extra]
status = 400
problem_title = "The path's uuid is not in RFC 9562 text form"
areas = ["read", "erase"]
+++

## What happened {#when}

Each [vCon](@/docs/glossary.md#vcon) has a uuid, a number of 128 bits that names it. In the address it is
written with 36 characters: 32 digits from `0` to `f`, and hyphens after the 8th,
12th, 16th and 20th. This address had something else there.

```sh
curl -sS "$URL/vcons/01a0c3f27b1e8d4a9c215e7f0a1b2c12" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 400,
  "title": "The path's uuid is not in RFC 9562 text form",
  "type": "https://vcon-server.com/problems/bad-path-uuid"
}
```

## What to do {#what-to-do}

1. **Is the variable empty or cut off?** A uuid has 36 characters:

   ```sh
   UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c12
   echo "${#UUID}"
   ```

   ```text
   36
   ```

2. **Are the hyphens missing?** This puts them back:

   ```sh
   echo 01a0c3f27b1e8d4a9c215e7f0a1b2c12 | sed -E 's/^(.{8})(.{4})(.{4})(.{4})(.{12})$/\1-\2-\3-\4-\5/'
   ```

   ```text
   01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c12
   ```

3. **Is there a `urn:uuid:`, a `{` or a quotation mark around it?** Take it away.

The uuid of a vCon is its member `uuid`: `jq -r .uuid call.vcon` prints it from a
file.

## How to see that it is repaired

Any other answer than this one, for example `200`, or
[`not-found`](@/problems/not-found.md) if the [tenant](@/docs/glossary.md#tenant) has no such vCon.

## Can I send the request again?

Yes, corrected. Nothing was read or changed.

## Related

- [`bad-uuid`](@/problems/bad-uuid.md): the uuid inside the vCon is wrong.
