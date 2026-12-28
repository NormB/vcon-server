+++
title = "Roles, scopes and a tenant's role cap"
description = "Limit what the administrator of a tenant may hand out: set the tenant's role cap, and see which scope each role stands for."
weight = 41

[extra]
group = "how-to"
+++

You let a customer or a department manage its own [tenant](@/docs/glossary.md#tenant). Its administrator can then make
keys. With a **role cap** you say which kinds. This one allows only keys that read or administer, so a key that
writes is refused:

```text
$ vcon-server tenant set-role-cap $TENANT --role reader --role tenant-admin
$ curl https://vcon.example.com:8443/tenant/keys -H "Authorization: Bearer $ADMIN" -d '{"scopes":["write"],"label":"producer"}'
422 https://vcon-server.com/problems/bad-scopes
```

| The cap counts for | Today |
|---|---|
| keys that the tenant's administrator makes from now on | **yes**: [try it](@/docs/tenant-administration.md#keys-stay-within-the-tenant-s-role-cap) |
| keys that exist already, and those you make with `key create` on the host | no |
| [memberships](@/docs/glossary.md#role) of people in the tenant | the cap is kept, but nobody can sign in yet: [preview](@/docs/users-and-memberships.md) |

A cap names roles, and a key has [scopes](@/docs/glossary.md#scope). Each role stands for one scope, and
[the table below](#the-scope-each-role-gives) says which. The steps on this page set a cap and show its effect on a
membership, because that needs no second key.

## Before you start

- The server from [getting started](@/docs/getting-started.md), with its tenant `acme`. It may be running.
- A shell on its host with `sudo`. There is no HTTP route for a cap: it is set only on the host, like an
  [operator key](@/docs/glossary.md#operator-key).
- One shell for every step: later steps use variables that earlier steps set.

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
ACME=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
```

## The scope each role gives

| Role | Scope | The scope allows |
|---|---|---|
| `reader` | `read` | `GET /vcons`, `GET /vcons/{uuid}`, `GET /vcons/{uuid}/consent`, and `POST /vcons/search` when search is on |
| `producer` | `write` | `POST /vcons`, `PUT /vcons/{uuid}`, `POST /vcons/{uuid}/renew`, and `PUT` and `DELETE /vcons/{uuid}/consent` |
| `records` | `delete` | `DELETE /vcons/{uuid}` and `POST /vcons/{uuid}/erase-party` |
| `legal` | `legal` | the `/legal/` routes |
| `auditor` | `audit` | `GET /audit`, `GET /audit/checkpoints` and `GET /audit/checkpoint-keys` |
| `tenant-admin` | `tenant_admin` | the `/tenant/` routes |
| `operator` | `admin` | the `/admin/` routes, but for `GET /admin/inventory` |

The first six are the roles of a membership in a tenant; `operator` is the
one role of an operator membership. The role is spelled `tenant-admin` and
its scope `tenant_admin`. A tenant key may hold `tenant_admin` too
(`key create --scope tenant_admin`), and such a key reaches the `/tenant/`
routes: see [administer a tenant with a key](@/docs/tenant-administration.md).
No role gives `metrics`, the scope of an operator key that a metrics
scraper holds alone (see [metrics](@/docs/http-api.md#metrics)), nor
`inventory`, the scope of one that reads `GET /admin/inventory` alone (see
[read several servers as a fleet](@/docs/fleet.md)).

## Read a membership's scopes

Make a user and give it two roles in `acme`:

```sh
CLERK=$(sudo -u vcon vcon-server user add "Records clerk" --config $CONFIG | jq -r .id)
sudo -u vcon vcon-server membership grant $CLERK --tenant $ACME \
  --role reader --role records --config $CONFIG | jq -c .roles
```

```text
["reader","records"]
```

`user list` prints each membership's roles and, beside them, its scopes:

```sh
sudo -u vcon vcon-server user list --config $CONFIG \
  | jq -c --arg id "$CLERK" 'select(.id == $id) | .memberships[] | {roles, scopes}'
```

```text
{"roles":["reader","records"],"scopes":["read","delete"]}
```

## Set a tenant's role cap

A new tenant has no cap: a membership in it may be given any of the six
tenant roles. `tenant role-cap` prints the cap, `null` for none:

```sh
sudo -u vcon vcon-server tenant role-cap $ACME --config $CONFIG | jq -c .role_cap
```

```text
null
```

`tenant set-role-cap` takes the tenant and `--role` once for each role the
cap allows. It prints the cap, in the order of the table:

```sh
sudo -u vcon vcon-server tenant set-role-cap $ACME \
  --role auditor --role reader --config $CONFIG | jq -c .role_cap
```

```text
["reader","auditor"]
```

The cap holds at once, with the server running. A grant that names a role
outside it is refused, and gives none of the roles it names:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server membership grant $CLERK --tenant $ACME --role auditor --role legal --config $CONFIG
```

```text
vcon-server: a role named is outside the tenant's role cap
```

A grant within the cap is made:

```sh
sudo -u vcon vcon-server membership grant $CLERK --tenant $ACME --role auditor --config $CONFIG | jq -c .roles
```

```text
["reader","records","auditor"]
```

## A role granted before the cap

The clerk was given `records` before the cap was set, and the cap leaves
`records` out. The membership keeps the role in its row, and the role stops
counting: the membership's scopes are those of the roles the cap allows.

```sh
sudo -u vcon vcon-server user list --config $CONFIG \
  | jq -c --arg id "$CLERK" 'select(.id == $id) | .memberships[] | {roles, scopes}'
```

```text
{"roles":["reader","records","auditor"],"scopes":["read","audit"]}
```

To take the role out of the row as well, revoke it; a role outside the cap
can always be revoked:

```sh
sudo -u vcon vcon-server membership revoke $CLERK --tenant $ACME --role records --config $CONFIG | jq -c .roles
```

```text
["reader","auditor"]
```

A cap is on one tenant. It changes no other tenant's memberships and no
operator membership.

## Remove the cap

`--all` removes the cap, so every tenant role may be granted again, and a
role that had stopped counting counts again:

```sh
sudo -u vcon vcon-server tenant set-role-cap $ACME --all --config $CONFIG | jq -c .role_cap
```

```text
null
```

## Check the audit logs

Both commands are recorded in the admin log, refusals too. The target of a
`role_cap_set` record is the tenant's id, then the cap's roles or `all`;
the target of a `role_cap_read` record is the tenant's id:

```sh
sudo -u vcon vcon-server audit export --admin --config $CONFIG \
  | jq -r --arg acme "$ACME" 'select(.action | test("^role_cap_")) | "\(.action) \(.target | sub($acme; "acme")) \(.status)"'
```

```text
role_cap_read acme 200
role_cap_set acme/reader,auditor 200
role_cap_set acme/all 200
```

The refused grant is there as `membership_grant` with status 422:

```sh
sudo -u vcon vcon-server audit export --admin --config $CONFIG \
  | jq -r --arg id "$CLERK" 'select(.action == "membership_grant" and (.target | startswith($id))) | .status'
```

```text
200
422
200
```

A change of the cap is copied to the tenant's own log; a read of it is not:

```sh
sudo -u vcon vcon-server audit export --tenant $ACME --config $CONFIG \
  | jq -r 'select(.action | test("^role_cap_")) | .action'
```

```text
role_cap_set
role_cap_set
```

See [audit log records](@/docs/audit-log-records.md) for every action.

## When a step fails

- **`no tenant has this id`:** `tenant list` prints each tenant's id.
- **`a role cap is one or more of reader, producer, records, legal,
  auditor and tenant-admin`:** a `--role` is not one of the six names, or
  is `operator`, which no tenant membership holds. To allow every role, use
  `--all`.
- **`a role named is outside the tenant's role cap`:** `tenant role-cap`
  prints the roles the tenant allows. Grant only those, or widen the cap
  first.
- **`error: the argument '--all' cannot be used with '--role <ROLES>'`:**
  give the roles of the cap, or `--all` to remove it, not both.
- **A membership's `scopes` are fewer than its `roles`:** the tenant's cap
  leaves a role out. `tenant role-cap` prints the cap.
- **`a tenant key's scopes are one or more of write, read, delete, legal,
  audit and tenant_admin, each named once`:** a key takes the scope's name,
  `tenant_admin`, not the role's, `tenant-admin`.
- **`the registry cannot be opened: … schema version 18 is not one this
  build knows`:** an older binary is reading a data directory that a newer
  one has opened; the number is the schema version the newer one wrote. See
  [go back to the old version](@/docs/upgrading.md#go-back-to-the-old-version).

## Clean up

The cap was removed above. To leave the server with no active user from
this page:

```sh
sudo -u vcon vcon-server user deactivate $CLERK --config $CONFIG
sudo -u vcon vcon-server tenant role-cap $ACME --config $CONFIG | jq -c .role_cap
```

```text
null
```

## Next

- [Administer a tenant with a key](@/docs/tenant-administration.md): hand a tenant to its own administrator.
- [Use keys and scopes](@/docs/keys-and-scopes.md): give each program its own key.
