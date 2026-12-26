+++
title = "Administer a tenant with a key"
description = "Give a tenant's administrator a key, then read and change the tenant's settings, issue and revoke the tenant's keys within its role cap, list its memberships, and find each call in the tenant's audit log."
weight = 42

[extra]
group = "how-to"
+++

A tenant's administrator looks after one tenant without the operator's
key: it reads and changes the tenant's settings, issues and revokes the
tenant's own keys, lists the tenant's memberships, and reads what the tenant
keeps against its limits. Each of those is a
route under `/tenant`, and each needs a key of the tenant that holds the
scope `tenant_admin`. Only the operator issues such a key. This how-to
gives a tenant an administrator's key and uses every route with it.

A route under `/tenant` takes no tenant's id: it works in the tenant of the
key that asks, and nowhere else. The operator's key is refused on all of
them.

This is the third part of sign-in. The settings are stored and answered
now. A [session](@/docs/session-origin.md) takes the two session limits
when it starts, and no sign-in method starts one yet; nothing reads the
masking settings yet, and the console will. Until then, set them to decide
them ahead of time.

The routes are new in 0.4.4; release 0.4.3 does not have them. CI runs
every command on this page against a live server, after
[getting started](@/docs/getting-started.md), and checks each answer.

## Before you start

- A server of release 0.4.4 or later, set up as in
  [getting started](@/docs/getting-started.md), with the tenant `acme`,
  running and reachable at its address, here
  `https://vcon.example.com:8443`.
- A shell on the server's host, as an account that may run commands as the
  server's account (`sudo -u vcon`): the operator makes the
  administrator's key, the role cap and the example user there.
- `curl` and `jq` on that machine. Nothing changes on any other system.
- One shell for every step: later steps use variables that earlier steps set.

## Give the tenant an administrator's key

The operator makes a key of the tenant with the scope `tenant_admin`. Keep
its id: the audit log names a key by it.

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
URL=https://vcon.example.com:8443
CA=/usr/local/share/vcon-server/ca.pem
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
CREATED=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope tenant_admin --label tenant-administrator --config $CONFIG)
ADMIN=$(echo "$CREATED" | jq -r .token)
ADMIN_ID=$(echo "$CREATED" | jq -r .id)
unset CREATED
```

Hand the token to the tenant's administrator over a channel you trust. The
key reaches the routes under `/tenant` and the routes any key reaches
(`GET /key`, `GET /health`); it reads no vCon and no audit log unless it
holds those scopes too.

## Read the tenant's settings

`GET /tenant/settings` answers every setting, each name with what was set
or, as here for a tenant that set nothing, its default:

```sh
curl -sS --cacert $CA "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" | jq -cS .
```

```text
{"analysis_sources":"off","consent_required":false,"encrypted_vcons":"auto","live_retention":"off","masking.auditor":true,"masking.legal":true,"masking.producer":true,"masking.reader":true,"masking.records":true,"masking.tenant-admin":true,"session.absolute_seconds":28800,"session.idle_seconds":900,"unlisted_members":"refuse","unversioned_vcons":"refuse","url_fetch":"off","voice_metadata":"off"}
```

| Setting | Value | While unset | Meaning |
|---|---|---|---|
| `masking.reader`, `masking.producer`, `masking.records`, `masking.legal`, `masking.auditor`, `masking.tenant-admin` | `true` or `false` | `true` | whether the console masks personal data for a user who holds the role |
| `session.idle_seconds` | 60 to 900 | 900 | how long a session lasts without a request |
| `session.absolute_seconds` | 300 to 28800 | 28800 | how long a session lasts at most |
| `consent_required` | `true` or `false` | `false` | whether a read of a vCon needs a consent record in force and a `Purpose` header it lists, and a list or a search shows only such vCons |
| `analysis_sources` | `off` or `require` | `off` | whether storing a vCon needs each `analysis` entry to name its `dialog` and `vendor` |
| `live_retention` | `off`, or a period such as `7y`, `18m` or `90d` | `off` | whether the purge sweep expires a live vCon that has not been renewed for that period |
| `voice_metadata` | `off` or `require` | `off` | whether storing a vCon needs each audio `recording` dialog to carry the codec and sampling rate of the [voice signal convention](@/docs/voice-signal.md) |
| `encrypted_vcons` | `auto`, `accept` or `refuse` | `auto` | whether an [encrypted vCon](@/docs/storing-vcons.md#encrypted-vcons), which the server cannot read or check, is stored |
| `unversioned_vcons` | `refuse` or `accept` | `refuse` | whether a vCon with no `vcon` member, which the drafts require, is stored when it keeps the rules of draft -05 or -04, with a warning; for producers written before the member was checked |
| `unlisted_members` | `refuse` or `accept` | `refuse` | whether a 0.5.0 vCon with a [member no draft defines](@/docs/storing-vcons.md#members-no-draft-defines) is stored while `extensions` lists no extension, or whatever the member's name, with a warning |
| `url_fetch` | `off` or `require` | `off` | whether storing a vCon [fetches each file it refers to by `url`](@/docs/storing-vcons.md#files-at-a-url) and refuses it unless every file is fetched and keeps the draft's rules |

`session.idle_seconds` is never above `session.absolute_seconds`.

`consent_required` is the one setting that governs reads of vCons. While
it is `true`, a read of a vCon with `GET /vcons/{uuid}` needs a `Purpose`
header that the vCon's consent record lists, and a record in force, or it
is refused; the MCP tool `vcon_get` is refused the same way unless it is
given a `purpose` argument. Since 0.7.3 the list and the search need a purpose
too, and show only vCons whose record lists it. Turn it on only when the vCons that tenants
read have records. The console and the terminal UI ask the operator for a
purpose when a read or the list is refused without one. The
rule, the refusals and what it does not cover are in
[reading under consent](@/docs/http-api.md#reading-under-consent).

A change is in force at once on the server that took it. On another server
that shares the registry it is in force within about 10 seconds, as a change
of [tenant limits](@/docs/tenant-limits.md) is.
A tenant whose stored settings cannot be read is held to all five rules
(`consent_required` on, `analysis_sources`, `voice_metadata` and
`url_fetch` at `require`, `encrypted_vcons` at `refuse`), and the server
logs the damage.

While `analysis_sources` is `require`, a vCon sent to `POST /vcons`,
`PUT /vcons/{uuid}` or the MCP tools `vcon_store` and `vcon_replace` is
refused with [`analysis-unsourced`](@/problems/analysis-unsourced.md) (422)
unless every entry of its `analysis` has a `dialog` (or, in a vCon of
0.5.0, `sessions`, `attachment` or `analysis`) and a `vendor`; see
[what is checked](@/docs/storing-vcons.md#a-source-for-each-insight). A vCon
already stored is not changed. A change is in force at once on the server
that took it, and within about 10 seconds on another that shares the
registry, as for `consent_required`.

While `voice_metadata` is `require`, the same routes refuse, with
[`voice-unspecified`](@/problems/voice-unspecified.md) (422), a vCon with an
audio `recording` dialog that has no `voice_signal` with a `codec` and a
`sampling_rate_hz`; see [voice signal and speaker](@/docs/voice-signal.md).
It does not check who spoke. A vCon already stored is not changed, and a
change is in force as for `analysis_sources`.

While `url_fetch` is `require`, the same routes fetch each file a vCon
refers to by `url`, where the server's
[`[url_fetch]`](@/docs/configuration.md#files-at-a-url) table lets them,
and refuse the vCon unless every file is fetched and keeps the rules only
the file can judge: its `content_hash`, its media type, and the channels
of a recording. What is checked, and the refusals, are on
[storing vCons](@/docs/storing-vcons.md#files-at-a-url). A server whose
`url_fetch.hosts` lists no host fetches nothing, so the setting refuses
every vCon with a `url`. A vCon already stored is not changed, and a
change is in force as for `analysis_sources`.

`encrypted_vcons` says what the same routes do with an encrypted (JWE)
vCon. The server holds no producer's key and cannot read one, so none of
the checks above can run on it, and neither can a check of a lawful basis
or a consent recorded inside it.

- `auto`, as it is while unset: an encrypted vCon is stored as received,
  unless `analysis_sources`, `voice_metadata` or `url_fetch` is
  `require`, or the server's [`signatures.require`](@/docs/configuration.md#signed-vcons) is
  `true`. Then it is refused with
  [`encrypted-refused`](@/problems/encrypted-refused.md) (422), and the
  answer names the setting that cannot be checked.
- `accept`: it is stored as received whatever is in force. Set this to
  say that the tenant stores encrypted vCons unchecked.
- `refuse`: it is refused.

Each one stored is logged and counted as unchecked, and each refusal is
recorded. A vCon already stored is not changed, and a change is in force
as for `analysis_sources`. See
[encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).

`live_retention` makes live vCons expire, which no other setting does. While
it is `off`, a live vCon is kept for ever. Set to a period such as `7y`,
`18m` or `90d`, each live vCon expires when that period has passed since the
latest of its current version's store time, its last renewal
(`POST /vcons/{uuid}/renew`) and the time the setting was set or last
changed. The last makes turning it on safe: **nothing expires until one full
period after the setting was set**, however old the tenant's vCons are, and a
change to another period counts from the change. The purge sweep deletes an
expired vCon as `DELETE /vcons/{uuid}` does and records `expire`; a vCon under
a legal hold never expires. A period of zero is refused. What it means with
the tenant's own `retention`, the renewal and the limits are in
[expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons).
Unlike the settings above, it is not carried in the table of limits the
requests read: the sweep reads it from the registry, so a change is in force
at the next sweep, up to `purge_interval` later. A tenant whose stored
settings cannot be read expires nothing.

## Change settings

`PUT /tenant/settings` takes a JSON object of the names to change. A name
left out is not changed. The answer is every setting after the change:

```sh
curl -sS --cacert $CA -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"masking.legal":false,"session.idle_seconds":300}' \
  | jq -c '[."masking.legal", ."session.idle_seconds", ."masking.reader"]'
```

```text
[false,300,true]
```

A change with a name outside the list, a value of the wrong kind or a limit
outside its bounds is refused whole with `422` and the problem
[`bad-setting`](@/problems/bad-setting.md), and stores nothing:

```sh
curl -sS --cacert $CA -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"masking.reader":false,"session.idle_seconds":30}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
422 https://vcon-server.com/problems/bad-setting
```

`null` puts a name back to its default:

```sh
curl -sS --cacert $CA -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"session.idle_seconds":null}' \
  | jq -c '[."masking.legal", ."session.idle_seconds", ."masking.reader"]'
```

```text
[false,900,true]
```

## Issue a key for the tenant

`POST /tenant/keys` makes a key of the administrator's tenant. The body
names the scopes and a label; the answer carries the token once.

```sh
CREATED=$(curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["read"],"label":"reports"}')
REPORTS=$(echo "$CREATED" | jq -r .token)
REPORTS_ID=$(echo "$CREATED" | jq -r .id)
unset CREATED
curl -sS --cacert $CA "$URL/key" -H "Authorization: Bearer $REPORTS" | jq -c '{scopes}'
```

```text
{"scopes":["read"]}
```

An administrator gives a key one or more of `write`, `read`, `delete`,
`legal` and `audit`. It cannot make another administrator's key: only the
operator gives `tenant_admin`. The refusal is `422` with the problem
[`bad-scopes`](@/problems/bad-scopes.md):

```sh
curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["tenant_admin"],"label":"second-administrator"}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
422 https://vcon-server.com/problems/bad-scopes
```

## Keys stay within the tenant's role cap

The operator may set a [role cap](@/docs/roles-and-scopes.md) on the
tenant. The administrator then gives a key only the scopes of the roles the
cap allows. With a cap of `reader` and `tenant-admin`, a key that writes is
refused:

```sh
sudo -u vcon vcon-server tenant set-role-cap $TENANT --role reader --role tenant-admin --config $CONFIG | jq -c .role_cap
curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["write"],"label":"producer"}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
["reader","tenant-admin"]
422 https://vcon-server.com/problems/bad-scopes
```

The cap bounds the keys the administrator makes from then on. A key made
before the cap keeps its scopes until someone revokes it, and the cap does
not bound the operator's own `key create`. Remove the cap again for the
steps that follow:

```sh
sudo -u vcon vcon-server tenant set-role-cap $TENANT --all --config $CONFIG | jq -c .role_cap
```

```text
null
```

## List and revoke the tenant's keys

`GET /tenant/keys` lists the tenant's keys, oldest first, with their ids,
scopes, labels and times, and never a token:

```sh
curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  | jq -r --arg a "$ADMIN_ID" --arg r "$REPORTS_ID" '.[] | select(.id == $a or .id == $r) | "\(.label) \(.scopes | join(","))"'
```

```text
tenant-administrator tenant_admin
reports read
```

`DELETE /tenant/keys/{id}` revokes a key of the tenant, and the key's next
request is refused:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA -X DELETE "$URL/tenant/keys/$REPORTS_ID" -H "Authorization: Bearer $ADMIN"
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/key" -H "Authorization: Bearer $REPORTS"
```

```text
204
401
```

The id of a key of another tenant, or of an operator key, is answered `404`
[`unknown-key`](@/problems/unknown-key.md), as an id no key has, and
nothing is revoked. An administrator may revoke any key of its tenant, its
own included.

## Set a key's expiry and see when it was last used

A key expires 90 days after it is made. The body of `POST /tenant/keys`
may name another life with `expires_in_days`, from 1 to 365, or ask for a
key that never expires with `"no_expiry": true`. The answer carries the
expiry as `expires_at`, in UTC, and `null` for a key that never expires.
An expiry is a whole second (`2027-02-10T12:00:00Z`): the days are counted
from the second the key is made in, so a key lives up to one second less
than the days asked and never longer. Whole seconds are new in 0.4.5: a
key made by release 0.4.4 may have an expiry with a fraction of a second,
and keeps it.
Make a key that lives 30 days:

```sh
CREATED=$(curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["read"],"label":"monthly-report","expires_in_days":30}')
MONTHLY=$(echo "$CREATED" | jq -r .token)
MONTHLY_ID=$(echo "$CREATED" | jq -r .id)
echo "$CREATED" | jq -c '{has_expiry: (.expires_at != null)}'
unset CREATED
```

```text
{"has_expiry":true}
```

The list shows each key's `expires_at` and `last_used_at`. The server
writes `last_used_at` when it accepts a request by the key: the start of
the minute of the request, at most once a minute for one key. It is
`null` until the key's first request:

```sh
curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  | jq -r --arg id "$MONTHLY_ID" '.[] | select(.id == $id) | "\(.label) \(.last_used_at)"'
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/key" -H "Authorization: Bearer $MONTHLY"
curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  | jq -r --arg id "$MONTHLY_ID" '.[] | select(.id == $id) | "\(.label) \(.last_used_at != null)"'
```

```text
monthly-report null
200
monthly-report true
```

A life outside 1 to 365 days is refused with `422` and the problem
[`bad-expiry`](@/problems/bad-expiry.md), and no key is made:

```sh
curl -sS --cacert $CA "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["read"],"label":"too-long","expires_in_days":366}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
422 https://vcon-server.com/problems/bad-expiry
```

From its expiry on, a key's requests are answered `401` with the problem
[`key-expired`](@/problems/key-expired.md). Before that day, make the
client a new key and revoke the old one, as in
[rotate keys](@/docs/rotate-keys.md). The operator can refuse keys that
never expire: with `no_expiry = false` in the `[keys]` table of the
[configuration](@/docs/configuration.md), a body with `"no_expiry": true`
is also `bad-expiry`. A key made by release 0.4.3 or earlier has no
expiry; see
[keys made before the upgrade have no expiry](@/docs/upgrading.md#keys-made-before-the-upgrade-have-no-expiry).

## List the tenant's memberships

A [membership](@/docs/users-and-memberships.md) gives a user roles in the
tenant; the operator makes it on the host. Make one:

```sh
AUDITOR=$(sudo -u vcon vcon-server user add "Tenant auditor" --config $CONFIG | jq -r .id)
sudo -u vcon vcon-server membership grant $AUDITOR --tenant $TENANT --role auditor --config $CONFIG | jq -c .roles
```

```text
["auditor"]
```

`GET /tenant/memberships` lists the memberships in the tenant, oldest
first: each user's id and label, the roles granted, the scopes those roles
give under the tenant's role cap, and the time of the grant.

```sh
curl -sS --cacert $CA "$URL/tenant/memberships" -H "Authorization: Bearer $ADMIN" \
  | jq -c --arg id "$AUDITOR" '.[] | select(.user == $id) | {label, roles, scopes}'
```

```text
{"label":"Tenant auditor","roles":["auditor"],"scopes":["audit"]}
```

The list is read only: granting and revoking a role stay with the operator
until sign-in is released.

## Read the tenant's usage

`GET /tenant/usage` answers what the tenant keeps, in bytes, versions and
vCons, and the [limits](@/docs/tenant-limits.md) in force for it, each with
its source:

```sh
curl -sS --cacert $CA "$URL/tenant/usage" -H "Authorization: Bearer $ADMIN" | jq -c keys
```

```text
["limits","usage"]
```

## Check the tenant's audit log

Every call above is in the tenant's own log under the administrator's key,
refusals too, and in the operator's admin log. A `settings_set` record
names the settings changed and never a value:

```sh
sudo -u vcon vcon-server audit export --tenant $TENANT --config $CONFIG \
  | jq -r --arg key "$ADMIN_ID" 'select(.actor == $key) | "\(.action) \(.status)"'
```

```text
settings_read 200
settings_set 200
settings_set 422
settings_set 200
key_create 201
key_create 422
key_create 422
key_list 200
key_revoke 204
key_create 201
key_list 200
key_list 200
key_create 422
membership_list 200
usage_read 200
```

```sh
sudo -u vcon vcon-server audit export --tenant $TENANT --config $CONFIG \
  | jq -r --arg key "$ADMIN_ID" --arg tenant "$TENANT" 'select(.actor == $key and .action == "settings_set" and .status == 200) | .target | sub($tenant; "acme")'
```

```text
acme/masking.legal,session.idle_seconds
acme/session.idle_seconds
```

See [audit log records](@/docs/audit-log-records.md) for every action.

## When a step fails

- **`404` on a route under `/tenant`:** the server is release 0.4.3 or
  older. The routes are new in 0.4.4: [upgrade](@/docs/upgrading.md).
- **`403` [`forbidden`](@/problems/forbidden.md):** the key does not hold
  `tenant_admin`, or is an operator key. `GET /key` shows a key's scopes.
- **`403` [`wrong-listener`](@/problems/wrong-listener.md):** the server
  has an [operator listener](@/docs/operator-listener.md), and the request
  went to it. The routes under `/tenant` are served at `listen`.
- **`422` [`bad-setting`](@/problems/bad-setting.md):** the body names a
  setting outside the table above, gives a masking setting something other
  than `true` or `false`, `analysis_sources`, `voice_metadata` or
  `url_fetch` something other than `off` or `require`, `encrypted_vcons` something other than
  `auto`, `accept` or `refuse`, `unversioned_vcons` or `unlisted_members`
  something other than `refuse` or `accept`, `live_retention` something other than `off`
  or a period of `1` or more followed by `y`, `m` or `d`, gives a limit
  outside its bounds, or would leave
  `session.idle_seconds` above `session.absolute_seconds`. To raise both
  limits, send both in one request.
- **`422` [`bad-scopes`](@/problems/bad-scopes.md):** the key asked for
  holds `tenant_admin`, `admin`, no scope, or a scope outside the tenant's
  role cap. `vcon-server tenant role-cap` prints the cap on the host.
- **`422` [`bad-expiry`](@/problems/bad-expiry.md):** `expires_in_days`
  is outside 1 to 365, is sent with `"no_expiry": true`, or the server's
  configuration sets `keys.no_expiry` to `false` and the body asks for no
  expiry.
- **`401` [`key-expired`](@/problems/key-expired.md):** the key is past
  its `expires_at`. The operator makes the administrator a new key with
  `key create`; an expired key cannot make its own replacement.
- **`last_used_at` is `null` after a request:** the request was refused,
  or the list was read by another key in the same minute before the
  request. The server writes the time when it accepts a request, to the
  minute.
- **`422` [`invalid-body`](@/problems/invalid-body.md):** the body is not
  JSON, or a key's body lacks `scopes` or `label`.
- **`key create` refuses `--scope tenant_admin`:** the binary
  is release 0.4.3 or older.
- **`the registry cannot be opened: … schema version 18 is not one this
  build knows`:** an older binary is reading a data directory that a newer
  one has opened; the number is the schema version the newer one wrote. See
  [go back to the old version](@/docs/upgrading.md#go-back-to-the-old-version).

## Clean up

Put the setting changed above back to its default, revoke the 30-day key
and the administrator's key, and deactivate the example user:

```sh
curl -sS --cacert $CA -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"masking.legal":null}' | jq -c '."masking.legal"'
sudo -u vcon vcon-server key revoke $MONTHLY_ID --config $CONFIG
sudo -u vcon vcon-server key revoke $ADMIN_ID --config $CONFIG
sudo -u vcon vcon-server user deactivate $AUDITOR --config $CONFIG
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN"
```

```text
true
401
```
