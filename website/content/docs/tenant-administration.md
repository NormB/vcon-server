+++
title = "Administer a tenant with a key"
description = "Let a department or a customer look after its own tenant: give it one administrator's key, and it makes and revokes its own keys, changes its settings and reads its usage."
weight = 42

[extra]
group = "how-to"
+++

A department or a customer can look after its own [tenant](@/docs/glossary.md#tenant). You give it one key, the
administrator's key. With it the department makes and revokes its own keys, changes its
settings and sees how much it stores. It does not have to ask you each time, and it cannot
reach any other tenant.

| Task | You, the operator | The tenant's administrator |
|---|---|---|
| Make the administrator's key | yes | no |
| Make keys that store, read, delete or audit | yes | yes, for its own tenant |
| Change the tenant's settings | no | yes |
| Set rates, quotas and the [role cap](@/docs/roles-and-scopes.md) | yes | no |
| Read vCons | no | only with a key that holds `read` |

The administrator's key holds the scope `tenant_admin`. It is for the routes under `/tenant`.
These name no tenant: each works in the tenant of the key that asks.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
```

## Give the tenant an administrator's key

This step is yours, on the server's host. Keep the id of the key as well: the
[audit log](@/docs/glossary.md#audit-log) names a key by its id.

```sh
CREATED=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope tenant_admin \
  --label tenant-administrator --config $CONFIG)
ADMIN=$(echo "$CREATED" | jq -r .token)
ADMIN_ID=$(echo "$CREATED" | jq -r .id)
unset CREATED
```

Hand the token `$ADMIN` to the administrator over a channel you trust. This key alone reads no
[vCon](@/docs/glossary.md#vcon) and no audit log. All steps from here on are the administrator's, unless they say
otherwise.

## Issue a key for the tenant

The department needs a key for its reports. The body names the scopes and a label, and the
answer shows the key once:

```sh
CREATED=$(curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["read"],"label":"reports"}')
REPORTS=$(echo "$CREATED" | jq -r .token)
REPORTS_ID=$(echo "$CREATED" | jq -r .id)
unset CREATED
curl -sS "$URL/key" -H "Authorization: Bearer $REPORTS" | jq -c '{scopes}'
```

```text
{"scopes":["read"]}
```

The administrator can give `write`, `read`, `delete`, `legal` and `audit`. It cannot make a
second administrator: only you can. The server refuses with
[`bad-scopes`](@/problems/bad-scopes.md):

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["tenant_admin"],"label":"second-administrator"}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
422 https://vcon-server.com/problems/bad-scopes
```

## List and revoke the tenant's keys

The list shows each key's id, scopes, label and times, and never the key itself:

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  | jq -r --arg a "$ADMIN_ID" --arg r "$REPORTS_ID" '.[] | select(.id == $a or .id == $r) | "\(.label) \(.scopes | join(","))"'
```

```text
tenant-administrator tenant_admin
reports read
```

Revoke the key of the reports. Its next request is refused:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/tenant/keys/$REPORTS_ID" \
  -H "Authorization: Bearer $ADMIN"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $REPORTS"
```

```text
204
401
```

The administrator can revoke every key of its tenant, its own too. The id of any other key
answers [`unknown-key`](@/problems/unknown-key.md), and nothing is revoked.

## Set a key's expiry and see when it was last used

A key ends 90 days after it is made. `expires_in_days` sets another number, from 1 to 365, and
`"no_expiry": true` makes a key that does not end. The answer names the end as `expires_at`, in
whole seconds of UTC. Make a key for 30 days:

```sh
CREATED=$(curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["read"],"label":"monthly-report","expires_in_days":30}')
MONTHLY=$(echo "$CREATED" | jq -r .token)
MONTHLY_ID=$(echo "$CREATED" | jq -r .id)
echo "$CREATED" | jq -c '{has_expiry: (.expires_at != null)}'
unset CREATED
```

```text
{"has_expiry":true}
```

`last_used_at` in the list helps to find a key that nobody uses. It is the minute of the last
request that the server accepted, and `null` before the first one:

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  | jq -r --arg id "$MONTHLY_ID" '.[] | select(.id == $id) | "\(.label) \(.last_used_at)"'
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $MONTHLY"
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  | jq -r --arg id "$MONTHLY_ID" '.[] | select(.id == $id) | "\(.label) \(.last_used_at != null)"'
```

```text
monthly-report null
200
monthly-report true
```

More than 365 days are refused, and no key is made:

```sh
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["read"],"label":"too-long","expires_in_days":366}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
422 https://vcon-server.com/problems/bad-expiry
```

After its end, a key answers [`key-expired`](@/problems/key-expired.md). Before that day, make
a new key and [replace the old one](@/docs/rotate-keys.md). You, the operator, can refuse keys
without an end: set `no_expiry = false` in the `[keys]` table of the
[configuration](@/docs/configuration.md).

## Keys stay within the tenant's role cap

You, the operator, can limit what the administrator may give. A
[role cap](@/docs/roles-and-scopes.md) names the roles the tenant may use. Here it allows
reading and administration, so a key that writes is refused:

```sh
sudo -u vcon vcon-server tenant set-role-cap $TENANT --role reader --role tenant-admin \
  --config $CONFIG | jq -c .role_cap
curl -sS "$URL/tenant/keys" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"scopes":["write"],"label":"producer"}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
["reader","tenant-admin"]
422 https://vcon-server.com/problems/bad-scopes
```

The cap counts for keys the administrator makes from now on. It changes no older key, and does
not limit your own `key create`. Remove it again:

```sh
sudo -u vcon vcon-server tenant set-role-cap $TENANT --all --config $CONFIG | jq -c .role_cap
```

```text
null
```

## Read the tenant's settings

The answer has every setting. This tenant has set nothing, so all are the defaults:

```sh
curl -sS "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" | jq -cS .
```

```text
{"analysis_sources":"off","consent_required":false,"encrypted_vcons":"auto","live_retention":"off","masking.auditor":true,"masking.legal":true,"masking.producer":true,"masking.reader":true,"masking.records":true,"masking.tenant-admin":true,"session.absolute_seconds":28800,"session.idle_seconds":900,"unlisted_members":"refuse","unversioned_vcons":"refuse","url_fetch":"off","voice_metadata":"off"}
```

[What the settings do](#what-the-settings-do) has more on those that need care.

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

## Change settings

Send the names to change. A name left out stays as it is. The answer is every setting after the
change:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"masking.legal":false,"session.idle_seconds":300}' \
  | jq -c '[."masking.legal", ."session.idle_seconds", ."masking.reader"]'
```

```text
[false,300,true]
```

If one value is wrong, the whole change is refused, and nothing is stored:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"masking.reader":false,"session.idle_seconds":30}' \
  | jq -r '"\(.status) \(.type)"'
```

```text
422 https://vcon-server.com/problems/bad-setting
```

`null` sets a name back to its default:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"session.idle_seconds":null}' \
  | jq -c '[."masking.legal", ."session.idle_seconds", ."masking.reader"]'
```

```text
[false,900,true]
```

## List the tenant's memberships

A [membership](@/docs/users-and-memberships.md) gives a user a role in the tenant. No request
uses it yet. You, the operator, make one on the host:

```sh
AUDITOR=$(sudo -u vcon vcon-server user add "Tenant auditor" --config $CONFIG | jq -r .id)
sudo -u vcon vcon-server membership grant $AUDITOR --tenant $TENANT --role auditor \
  --config $CONFIG | jq -c .roles
```

```text
["auditor"]
```

The administrator sees each user with the roles and the scopes these give, oldest first. It can
read this list and not change it:

```sh
curl -sS "$URL/tenant/memberships" -H "Authorization: Bearer $ADMIN" \
  | jq -c --arg id "$AUDITOR" '.[] | select(.user == $id) | {label, roles, scopes}'
```

```text
{"label":"Tenant auditor","roles":["auditor"],"scopes":["audit"]}
```

## Read the tenant's usage

`usage` counts the bytes, the versions and the vCons that the tenant keeps. `limits` are the
[rates and quotas](@/docs/tenant-limits.md) it is held to:

```sh
curl -sS "$URL/tenant/usage" -H "Authorization: Bearer $ADMIN" | jq -c keys
```

```text
["limits","usage"]
```

## Check the tenant's audit log

Every call above is in the tenant's log, refusals too, under the id of the administrator's key:

```sh
sudo -u vcon vcon-server audit export --tenant $TENANT --config $CONFIG \
  | jq -r --arg key "$ADMIN_ID" 'select(.actor == $key) | "\(.action) \(.status)"'
```

```text
key_create 201
key_create 422
key_list 200
key_revoke 204
key_create 201
key_list 200
key_list 200
key_create 422
key_create 422
settings_read 200
settings_set 200
settings_set 422
settings_set 200
membership_list 200
usage_read 200
```

A `settings_set` record names the settings that were changed, and never a value:

```sh
sudo -u vcon vcon-server audit export --tenant $TENANT --config $CONFIG \
  | jq -r --arg key "$ADMIN_ID" --arg tenant "$TENANT" 'select(.actor == $key and .action == "settings_set" and .status == 200) | .target | sub($tenant; "acme")'
```

```text
acme/masking.legal,session.idle_seconds
acme/session.idle_seconds
```

See [audit log records](@/docs/audit-log-records.md) for every action.

## What the settings do

### When a change counts

A change counts at once on the server that took it. Another server with the same registry sees
it within about 10 seconds. No setting changes a vCon that is already stored. If a tenant's
stored settings cannot be read, the server applies the strict value of `consent_required`,
`analysis_sources`, `voice_metadata`, `url_fetch` and `encrypted_vcons`, and logs the damage.

### Settings for a later release

`masking.*` and `session.*` are stored and answered, and nothing uses them yet. They are for
sign-in, which does not exist yet. `session.idle_seconds` is never above
`session.absolute_seconds`.

### `consent_required`: a purpose for each read

While this is `true`, a read of a vCon needs a header `Purpose`, and the vCon needs a
[consent record](@/docs/glossary.md#consent-record) in force that lists that purpose. The MCP tool `vcon_get` needs its
argument `purpose` in the same way. Since 0.7.3 a list or a search needs a purpose too, and
shows only the vCons whose record lists it. **Turn it on only when the vCons have records.**
[Reading under consent](@/docs/http-api.md#reading-under-consent) has the rules and the
refusals.

### Checks when a vCon is stored

These count for `POST /vcons`, `PUT /vcons/{uuid}` and the MCP tools `vcon_store` and
`vcon_replace`. A vCon that does not pass is refused with `422`:

| Setting | What each vCon needs | Refusal |
|---|---|---|
| `analysis_sources` = `require` | each `analysis` entry names its source (`dialog`, or in 0.5.0 also `sessions`, `attachment` or `analysis`) and its `vendor`; see [a source for each insight](@/docs/storing-vcons.md#a-source-for-each-insight) | [`analysis-unsourced`](@/problems/analysis-unsourced.md) |
| `voice_metadata` = `require` | each audio `recording` has a `voice_signal` with `codec` and `sampling_rate_hz`; see [voice signal and speaker](@/docs/voice-signal.md). It does not check who spoke | [`voice-unspecified`](@/problems/voice-unspecified.md) |
| `url_fetch` = `require` | the server can fetch each file named by `url`, and the file fits its `content_hash`, its media type and its channels; see [files at a URL](@/docs/storing-vcons.md#files-at-a-url) | named there |

The server fetches only from the hosts that the operator lists in
[`[url_fetch]`](@/docs/configuration.md#files-at-a-url). While that list is empty,
`url_fetch` = `require` refuses every vCon with a `url`.

### `encrypted_vcons`: vCons the server cannot read

The server has no key for an [encrypted vCon](@/docs/glossary.md#encrypted-vcon), so none of the checks above can run on
one.

- `auto`: it is stored as received. But if a check above is set to `require`, or the server's
  [`signatures.require`](@/docs/configuration.md#signed-vcons) is `true`, it is refused with
  [`encrypted-refused`](@/problems/encrypted-refused.md), and the answer names the setting.
- `accept`: it is stored as received in every case. You say with it that you know it is not
  checked.
- `refuse`: it is always refused.

Each one stored is logged and counted as unchecked. See
[encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).

### `live_retention`: an end for vCons nobody deleted

While this is `off`, a vCon that nobody deletes is kept for ever. With a period such as `7y`,
`18m` or `90d`, a vCon expires when that period has passed since the latest of these: its
current version was stored, it was last renewed (`POST /vcons/{uuid}/renew`), or the setting was
last changed. So **nothing expires until one full period after you set it**, however old the
vCons are.

The purge sweep deletes an expired vCon as `DELETE /vcons/{uuid}` does, and records `expire`. A
vCon under a [legal hold](@/docs/glossary.md#legal-hold) does not expire, and a tenant whose settings cannot be read
expires nothing. A period of zero is refused. A change counts at the next sweep, up to
`purge_interval` later. See
[expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons).

## When a step fails

- **A `curl` error, or `401` or `503` where this page shows another answer:** see
  [when a request fails](@/docs/getting-started.md#when-a-request-fails).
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
- **`the registry cannot be opened: … schema version 18 is not one this
  build knows`:** an older binary is reading a data directory that a newer
  one has opened; the number is the schema version the newer one wrote. See
  [go back to the old version](@/docs/upgrading.md#go-back-to-the-old-version).

## Clean up

Put the setting changed above back to its default, revoke the 30-day key
and the administrator's key, and deactivate the example user:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $ADMIN" \
  -H 'Content-Type: application/json' -d '{"masking.legal":null}' | jq -c '."masking.legal"'
sudo -u vcon vcon-server key revoke $MONTHLY_ID --config $CONFIG
sudo -u vcon vcon-server key revoke $ADMIN_ID --config $CONFIG
sudo -u vcon vcon-server user deactivate $AUDITOR --config $CONFIG
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/tenant/settings" \
  -H "Authorization: Bearer $ADMIN"
unset CURL_CA_BUNDLE
```

```text
true
401
```

## Next

- [Which scope for which program](@/docs/keys-and-scopes.md)
- [Set a rate and a quota for the tenant](@/docs/tenant-limits.md)
