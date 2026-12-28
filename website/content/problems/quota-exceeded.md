+++
title = "quota-exceeded"
template = "problem.html"
[extra]
status = 507
problem_title = "The write would pass the tenant's storage quota"
areas = ["store"]
needs = "a tenant that may keep one vCon and has one"
before = '''
curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c20", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
curl -sS -f -o /dev/null -X PUT "$URL/admin/tenants/$TENANT/limits" -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"vcons": 1}'
'''
after = '''
curl -sS -f -o /dev/null -X PUT "$URL/admin/tenants/$TENANT/limits" -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"vcons": null}'
'''
+++

## What happened {#when}

A quota is the most that a [tenant](@/docs/glossary.md#tenant) may keep on the server. This [vCon](@/docs/glossary.md#vcon) would go past
it, so it was not stored. What is there already can still be read, listed and
deleted.

```sh
VCON='{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c21", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$VCON" | jq .
```

```text
{
  "limit": "vcons",
  "quota": 1,
  "status": 507,
  "title": "The write would pass the tenant's storage quota",
  "type": "https://vcon-server.com/problems/quota-exceeded",
  "used": <number>
}
```

`limit` says what is counted: `vcons` or `bytes`. `used` is what the tenant has, and
`quota` what it may have.

## What to do {#what-to-do}

1. See what the tenant uses:

   ```sh
   curl -sS "$URL/tenant/usage" -H "Authorization: Bearer $KEY" | jq -c '{usage, bytes: .limits.bytes, vcons: .limits.vcons}'
   ```

   ```text
   {"usage":{"bytes":<bytes>,"vcons":<number>,"versions":<number>},"bytes":{"source":"server","value":null},"vcons":{"source":"tenant","value":1}}
   ```

2. Then one of these:

   - **Give the tenant more.** The operator does it while the server runs:

     ```sh
     curl -sS -X PUT "$URL/admin/tenants/$TENANT/limits" -H "Authorization: Bearer $OPS" \
       -H "Content-Type: application/json" -d '{"vcons": 100000}' | jq -c .limits.vcons
     ```

     ```text
     {"source":"tenant","value":100000}
     ```

   - **Make room.** To delete vCons is not enough: a deleted vCon and every older
     version count until they are purged, which is when the server erases them for
     good. How long that takes is the [retention period](@/docs/glossary.md#retention-period) of the tenant. See
     [retention](@/docs/retention-and-holds.md#the-rule).

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$VCON"
```

```text
201
```

## Can I send the request again?

Yes, and you must: what was refused is not kept anywhere. Let the program keep the
vCon until it gets `201` or `200`.

## Related

- [Tenant limits](@/docs/tenant-limits.md)
- [`directory-full`](@/problems/directory-full.md)
