+++
title = "holds-vcons"
template = "problem.html"
[extra]
status = 409
problem_title = "The tenant holds vCons; removing them needs force"
areas = ["admin"]
needs = "a second tenant, whose id is in <code>LEAVING</code>, with one vCon"
before = '''
LEAVING=$(curl -sS -f "$URL/admin/tenants" -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"name": "leaving"}' | jq -r .id)
THEIRS=$(curl -sS -f "$URL/admin/tenants/$LEAVING/keys" -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"label": "store", "scopes": ["write"]}' | jq -r .token)
small 62 | curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $THEIRS" -H "Content-Type: application/vcon" --data-binary @-
'''
+++

## What happened {#when}

The operator wanted to remove a [tenant](@/docs/glossary.md#tenant), and the tenant still has [vCons](@/docs/glossary.md#vcon). They would be gone for
ever, so the server asks for one word more. Nothing was removed.

```sh
curl -sS -X DELETE "$URL/admin/tenants/$LEAVING" -H "Authorization: Bearer $OPS" | jq .
```

```text
{
  "status": 409,
  "title": "The tenant holds vCons; removing them needs force",
  "type": "https://vcon-server.com/problems/holds-vcons"
}
```

Deleted vCons count too, as long as the server keeps them.

## Check these, in this order {#what-to-do}

1. **Is it the right tenant?** An id is easy to mix up. This prints its name:

   ```sh
   curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" | jq -r --arg id "$LEAVING" '.[] | select(.id == $id) | .name'
   ```

   ```text
   leaving
   ```

2. **Does somebody still need the vCons?** Then
   [export them](@/docs/export-parquet.md) first. A [backup](@/docs/backup-and-restore.md) of the
   server has them too.
3. **Remove the tenant and all its vCons.** Nobody can undo this:

   ```sh
   curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/admin/tenants/$LEAVING?force=true" -H "Authorization: Bearer $OPS"
   ```

   ```text
   204
   ```

## How to see that it is repaired

The tenant is no longer in the list:

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" | jq --arg id "$LEAVING" '[.[] | select(.id == $id)] | length'
```

```text
0
```

## Can I send the request again?

Not as it was. With `?force=true` it removes the tenant.

## Related

- [`under-hold`](@/problems/under-hold.md): a vCon is kept for a court case. `force` does not
  help then.
- [Remove a tenant](@/docs/second-tenant.md#remove-it)
