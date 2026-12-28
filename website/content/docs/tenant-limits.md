+++
title = "Tenant limits"
description = "Stop one tenant from using the whole server: limit its requests a second and its storage, for all tenants or for one, and see what a client gets that is past a limit."
weight = 45

[extra]
group = "how-to"
+++

Several [tenants](@/docs/glossary.md#tenant) share one server. Without a limit, one of them can send so many
requests that the others wait, or store so many [vCons](@/docs/glossary.md#vcon) that the disk is full. With a
limit, only the tenant that is past it is refused, and its client is told when to try again:

```text
HTTP/2 429
content-type: application/problem+json
retry-after: 1

{"limit":"tenant","retry_after_ms":660,"status":429,"title":"Too many requests from this key or tenant","type":"https://vcon-server.com/problems/rate-limited"}
```

There are four limits. Each one is off until you set it:

| Limit | Key in the configuration | A request past it gets |
|---|---|---|
| Requests a second of one key | `limits.rate.key` | 429 [`rate-limited`](@/problems/rate-limited.md), `limit` `"key"` |
| Requests a second of all the keys of one tenant | `limits.rate.tenant` | 429 [`rate-limited`](@/problems/rate-limited.md), `limit` `"tenant"` |
| Bytes one tenant keeps | `limits.quota.bytes` | 507 [`quota-exceeded`](@/problems/quota-exceeded.md), `limit` `"bytes"` |
| vCons one tenant keeps | `limits.quota.vcons` | 507 [`quota-exceeded`](@/problems/quota-exceeded.md), `limit` `"vcons"` |

The configuration sets them for every tenant. One tenant can have
[limits of its own](#set-one-tenant-s-own-limits). This page sets two small limits, runs into
them, gives one tenant more room, and takes the limits away.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`
and at least one vCon in it, as [the first vCon](@/docs/first-vcon.md) stores. Use one shell
for the whole page: later steps use what earlier steps set. `export CURL_CA_BUNDLE=…` tells
`curl` which certificate to trust. Leave that line out if yours comes from a public authority.

The page restarts the server twice.

Make a key of `acme` that may read and write:

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
KEY=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --scope write \
  --label limits --config $CONFIG | jq -r .token)
```

## Set the limits

Add two tables to the end of the configuration: one request a second for each tenant, and one
vCon for each tenant. The numbers are this small so that you can reach them below. Choose your
own from what a tenant needs:

```sh
printf '\n[limits.rate]\ntenant = 1\n\n[limits.quota]\nvcons = 1\n' \
  | sudo tee -a $CONFIG >/dev/null
```

The server reads its configuration when it starts, so restart it. Under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl restart vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Or, without systemd, stop it and start it again:

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

<!-- docs-test: only no-systemd; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

If a value is not allowed, the server does not start, and the last line in its log names the
key, such as `limits.rate.tenant must be more than 0: leave it out for no limit`.

## Send too many requests

Send two requests at once. The first is answered. The second is past one request a second:

```sh
sleep 1
curl -sS -o /dev/null -o /dev/null -w '%{http_code}\n' \
  -H "Authorization: Bearer $KEY" "$URL/vcons" "$URL/vcons"
```

```text
200
429
```

A refused client waits as many seconds as `Retry-After` says, and sends again:

```sh
sleep 1
curl -sS -o /dev/null -H "Authorization: Bearer $KEY" "$URL/vcons"
curl -sS -D - -o /dev/null -H "Authorization: Bearer $KEY" "$URL/vcons" | grep -i '^retry-after'
```

```text
retry-after: 1
```

`retry_after_ms` in the body has the same wait in milliseconds, and `limit` says whether the key
or the whole tenant was too fast. The tenant's [audit log](@/docs/glossary.md#audit-log) counts these refusals as
`rate_limited`: one record a minute for each key, with their number.

## Store too much

`acme` has a vCon already, so another one is past its quota of one:

```sh
sleep 1
OVER=01a2b7e8-b101-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
cat > over.vcon <<EOF
{"vcon": "0.5.0", "uuid": "$OVER", "created_at": "2026-10-23T12:00:00Z", "parties": []}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @over.vcon | jq -r '.type, .limit, .quota'
```

```text
https://vcon-server.com/problems/quota-exceeded
vcons
1
```

Nothing of it was kept. Reads, lists and deletes still work. Only a new vCon or a new version is
refused.

## Set one tenant's own limits

`acme` pays for more, or needs more. An operator can give it its own value for each limit. The
other tenants keep those of the configuration. No restart is needed.

First ask how much `acme` has. Then give it room for one vCon more:

```sh
KEPT=$(sudo -u vcon vcon-server tenant limits "$TENANT" --config $CONFIG | jq .usage.vcons)
sudo -u vcon vcon-server tenant limits "$TENANT" --vcons $((KEPT + 1)) --config $CONFIG \
  | jq -r .limits.vcons.source
```

```text
tenant
```

`tenant` says that the value is now the tenant's own. A server that runs reads the limits again
within about 10 seconds. So this tries until the vCon that was refused above is stored:

```sh
for try in $(seq 15); do
  sleep 2
  code=$(curl -sS -o /dev/null -w '%{http_code}' "$URL/vcons" \
    -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
    --data-binary @over.vcon)
  [ "$code" = 201 ] && break
done
echo "$code"
```

```text
201
```

Read the limits of the tenant, and where each one comes from:

```sh
sudo -u vcon vcon-server tenant limits "$TENANT" --config $CONFIG \
  | jq -c '.limits | {vcons: .vcons.source, rate: .rate.source, rate_value: .rate.value}'
```

```text
{"vcons":"tenant","rate":"server","rate_value":1}
```

`tenant` is a value of its own, `server` is that of the configuration, and a value of `null` is no
limit. The same answer has `usage`: what the tenant keeps now.

Take the tenant's own value away. Then the server's counts again:

```sh
sudo -u vcon vcon-server tenant limits "$TENANT" --vcons default --config $CONFIG \
  | jq -c '.limits.vcons'
```

```text
{"source":"server","value":1}
```

### The six names

| Flag | In the API | Limits |
|---|---|---|
| `--rate` | `rate` | requests a second of the tenant |
| `--rate-burst` | `rate_burst` | how many may come at once above the rate |
| `--key-rate` | `key_rate` | requests a second of each of its keys |
| `--key-burst` | `key_burst` | how many may come at once above that |
| `--bytes` | `bytes` | bytes the tenant keeps |
| `--vcons` | `vcons` | vCons the tenant keeps |

Each takes a number, or `default` for the server's value. A rate and a quota also take `none`: no
limit for this tenant.

Over HTTP, an [operator key](@/docs/glossary.md#operator-key) reads them with `GET /admin/tenants/{id}/limits` and sets them with
`PUT` at the same address, where `null` stands for `default`. A tenant cannot change its own
limits. With a key that has the scope `tenant_admin` it can read them and its usage at
`GET /tenant/usage`.

Every change is in the [audit logs](@/docs/audit-logs.md): as `tenant_limits` in the admin log, and as
`limits` in the tenant's.

## See how much each tenant keeps

`vcon-server tenant limits <id>`, as above, shows it for one tenant while the server runs. For all
tenants at once, `vcon-server check` counts everything again. It needs the server stopped. Under
systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
```

Or, without systemd:

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

Then:

```sh
sudo -u vcon vcon-server check --config $CONFIG \
  | jq -c 'select(.name == "acme") | .usage | keys'
```

```text
["bytes","vcons","versions"]
```

`bytes` counts every version that is kept, as it was sent. The server keeps its own count for the
quota. If the two differ, `check` says so. Then `vcon-server tenant recount <id>` counts the tenant
again, also while the server runs.

## Take the limits away

Remove the two tables, which are at the end of the file, and start the server again:

```sh
sudo sed -i '/^\[limits\.rate\]$/,$d' $CONFIG
```

Under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Or, without systemd:

<!-- docs-test: only no-systemd; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

Then revoke the key of this page:

```sh
KEY_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -r 'select(.label == "limits" and .revoked_at == null) | .id')
for id in $KEY_ID; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
rm over.vcon
unset CURL_CA_BUNDLE KEY
```

## What to know

- **A refusal for a rate costs little.** The server answers before it reads the body. A refusal for a
  quota comes after the body is read.
- **Bursts.** `limits.rate.key_burst` and `limits.rate.tenant_burst` say how many requests may come at
  once above the rate. Unset, it is one second of the rate.
  [Configuration](@/docs/configuration.md) has the bounds of each key.
- **Several servers on one PostgreSQL database.** Each server counts only the requests it gets. With N
  servers behind a load balancer, a tenant can send N times `limits.rate.tenant`. So set the rate to
  the total divided by N. The quota is one number for the whole database.
- **When a change is in force.** The server that takes `PUT` uses the new limits at once. Every other
  one reads them again when its copy is 10 seconds old, at the next request.

## When a step fails

- **The server does not start after the change.** The last line of its log names the key: a rate of 0
  or over 1000000, a burst without its rate, or a quota of 0. Correct the value, or leave the key out
  for no limit.
- **Two requests at once get 200 twice.** They were more than a second apart, or the server still has
  the old configuration. Check that it was restarted, and that `[limits.rate]` is in the file that
  `--config` names.
- **A client gets 429 and should not.** All the keys of a tenant share `limits.rate.tenant`, so another
  key of the tenant may be sending. Its audit log counts the refusals by key, as `rate_limited`.
- **A vCon is refused with 507, and the disk has room.** The quota counts every version, also deleted
  ones, until they are [purged](@/docs/glossary.md#purge). A replace adds its whole body, because the old version is
  kept. Raise `limits.quota.bytes`, or shorten the
  [retention period](@/docs/glossary.md#retention-period). `vcon-server tenant limits <id>` prints which value is in force.
- **A change with `tenant limits` does nothing.** Wait 10 seconds. If it still does nothing, the command
  used a configuration that names another data directory or database. Run it with the server's
  `--config`.
- **`tenant limits` refuses a value.** The line says why: a rate of 0 or over 1000000, a burst without
  its rate, a quota of 0 or over the largest, or a name that is not one of the six.

## Next

- [Tenants and keys](@/docs/tenants-and-keys.md): what a tenant is, and what its keys can do.
- [Administer a tenant with a key](@/docs/tenant-administration.md): let a department look at its own
  usage.
- [Operations](@/docs/operations.md): what else to watch on a server that runs.
