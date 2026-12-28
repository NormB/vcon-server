+++
title = "Read several servers as a fleet"
description = "Ask all your servers at once what they run and what needs attention: keys and certificates that end soon, old releases, and purges that wait."
weight = 38

[extra]
group = "how-to"
+++

You run more than one vcon-server: one for each region or customer, or a test server beside the real one. One command
asks them all what needs attention:

```text
$ vcon-server fleet inventory --hosts ~/fleet/hosts.toml
eu-1  answered  0.7.4 (a5294c05acf5…)  archive 51d61fea2e01…  group eu  host docs-test
warning key_expiring [eu-1]: 2 access keys expire within the server's 31 days: d562f8abc092ab0e, 52c841d230673eeb
```

Each server is one line, and each thing to look at is one more. If there is one, or if a server does not answer, the
command ends with status 1. So a timer can run it and tell you.

It works like this. Each server has an **inventory**, a small JSON answer about itself. It is off until you turn it on.
A key that can read the inventory, and nothing else, goes to the machine that asks. The answer holds no name of a
[tenant](@/docs/glossary.md#tenant), no label of a key, and nothing of a [vCon](@/docs/glossary.md#vcon).

A server reports about itself. So the command finds a server that somebody forgot, and not one that somebody took over
and that lies.

## Before you start

- **The server** from [getting started](@/docs/getting-started.md), and a shell on its host with `sudo`. For each
  further server, do the steps again on its host. The configuration changes and the server restarts.
  Requests wait or fail for the few seconds that takes.
- **A machine that reaches each server's operator listener**: the address
  in `operator.listen` on a server with an
  [operator listener](@/docs/operator-listener.md), else the address in
  `listen`. The inventory is served only where [operator keys](@/docs/glossary.md#operator-key) are served.
- **A released program**, or one built with `--features fleet`.
- **One shell for the steps.** Later steps use variables that earlier steps set. `export CURL_CA_BUNDLE=…` tells
  `curl` which certificate to trust. Leave it out if yours comes from a public authority.

## Steps

1. Set the variables the steps use:

   ```sh
   CONFIG=/etc/vcon-server/vcon-server.toml
   export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
   URL=https://vcon.example.com:8443
   ```

2. Turn the inventory on: add the table to the end of the configuration.
   `group` is optional: a name for the servers that should run one release,
   such as a region's.

   ```sh
   printf '\n[fleet]\ninventory = true\ngroup = "eu"\n' | sudo tee -a $CONFIG >/dev/null
   ```

3. Restart the server. Under systemd:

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
   …
   <time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
   …
   ```

   The first start with the inventory on makes `instance.id` in the data
   directory: the server's random id, kept across restarts and upgrades.

4. Make a key of the `inventory` [scope](@/docs/glossary.md#scope). It reads the inventory and nothing
   else: no other `/admin/` route, no metrics and no vCon. Like every
   operator key it is made on the server's host only:

   ```sh
   KEY_FLEET=$(sudo -u vcon vcon-server key create --operator --scope inventory \
     --label fleet-inventory --expires-days 90 --config $CONFIG | jq -r .token)
   ```

## Check it

The key reads the inventory:

```sh
curl -sS "$URL/admin/inventory" -H "Authorization: Bearer $KEY_FLEET" \
  | jq -r '.product, .schema_version, .identity.fleet_group, .catalog.backend'
```

```text
vcon-server
1
eu
local
```

An `admin` key is refused it, as every key without the scope is:

```sh
KEY_ADMIN=$(sudo -u vcon vcon-server key create --operator \
  --label fleet-admin --config $CONFIG | jq -r .token)
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/inventory" \
  -H "Authorization: Bearer $KEY_ADMIN"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants" \
  -H "Authorization: Bearer $KEY_FLEET"
```

```text
403
403
```

[The HTTP API](@/docs/http-api.md#inventory) lists every member of the
inventory, and what it does not report yet.

## Read every server at once

On the machine that reaches the servers, keep each server's key in a file
of its own that only you can read, and name each server in a hosts file:

```sh
mkdir -p -m 700 ~/fleet
install -m 600 /dev/null ~/fleet/eu-1.key
printf '%s\n' "$KEY_FLEET" > ~/fleet/eu-1.key
cat > ~/fleet/hosts.toml <<EOF
[[server]]
name = "eu-1"
url = "$URL"
key_file = "$HOME/fleet/eu-1.key"
ca = "$CURL_CA_BUNDLE"
EOF
```

A `[[server]]` table for each server: `name`, your name for it (letters,
digits, `.`, `_` and `-`); `url`, its operator listener, `https://`, a host
and a port; `key_file`; and `ca`, the certificates to trust for it (the
system's when absent). A top-level `tls_profile` sets the algorithms of
every connection, `hybrid` unless named, and since 0.7.1 a top-level
`allow_classical_tls = false` refuses a server without a post-quantum key
exchange. Then read them all:

<!-- docs-test: exit 1 -->
```sh
vcon-server fleet inventory --hosts ~/fleet/hosts.toml --allow-loopback --tls-days 120
```

```text
eu-1  answered  <release>
…
warning tls_expiring [eu-1]: the <algorithm> certificate of the one listener expires <time>
```

This server's name resolves to the loopback address, which is refused
unless `--allow-loopback` allows it: a fleet's servers are elsewhere. The
certificate getting started made lives 90 days at most, so `--tls-days 120`
finds it expiring; without the option the command looks 30 days ahead. A
listener with [two certificates](@/docs/post-quantum-tls.md#a-post-quantum-certificate)
has a line for each that expires, since 0.7.1. Any
finding, and any server that did not answer, makes the command exit 1.

Each server is one line: its name, `answered`, its release, its archive,
its group and its host. Servers that report one archive are on one
PostgreSQL database ([several servers on one
database](@/docs/postgres-catalog.md)), and a line lists each such archive's
servers. Then a line for each finding:

| Finding | Severity | When |
|---|---|---|
| `unreachable` | critical | the server did not answer with its inventory: the line says why, such as a refused connection, a refused key, a timeout or an address refused |
| `incompatible` | warning | the server answered an inventory of another `schema_version`, or something that is not an inventory, such as a proxy's own page |
| `version_split_group` | critical | the servers of one archive run different releases: they must run one |
| `version_split` | info | the servers of one group (`fleet.group`), or those in no group, run more than one release |
| `schema_pending` | warning | a tenant's catalog is not at its server's schema: run `vcon-server check` there |
| `key_expiring` | warning | access keys expire within **that server's** `keys.expiry_warning_days`; the line names their ids |
| `tls_expiring` | warning | a certificate of a listener expires within 30 days (`--tls-days`); since 0.7.1 the line names its key's algorithm |
| `purges_awaiting_rotation` | warning | a purge has waited more than 30 days (`--purge-days`) for `rekey tenant` |

`--json` prints one object, `{"servers", "archives", "findings"}`, for a
script.

The command asks at most 64 servers at once and gives each 10 seconds; it
connects only to the addresses the hosts file's names resolve to, never to
one a server reports, and never to a link-local, multicast or unspecified
address. Every text a server sends is printed with its control characters
replaced by U+FFFD, so a server cannot write to your terminal.

## When a step fails

- **`fleet.inventory: this build has no fleet support`** at start: the
  binary was built without the cargo feature `fleet`. Use a release binary,
  or build with `--features fleet`.
- **`404`, [`no-route`](@/problems/no-route.md)** from `/admin/inventory`:
  the configuration does not say `fleet.inventory = true`, the server was
  not restarted, or the request came to the tenant listener of a server
  with an operator listener.
- **`403`, [`forbidden`](@/problems/forbidden.md):** the key does not hold
  `inventory`. An `admin` key does not read the inventory; make a key with
  `--scope inventory`.
- **`the inventory cannot be set up`** at start: the message names
  `instance.id` in the data directory, which the server could not make or
  read. It holds 32 hexadecimal digits; a file damaged by hand is refused
  rather than replaced.
- **A server is `unreachable`** with `a loopback address`: its name
  resolves to `127.0.0.1` or `::1`. Use its real address, or
  `--allow-loopback` on one test host.
- **A server is `unreachable`** with `the server answered 401`: the key
  file's key is not one the server knows, or it expired.

## Clean up

Revoke the two keys this page made, and remove the files:

```sh
for id in $(sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label == "fleet-inventory" or .label == "fleet-admin") | .id'); do
  sudo -u vcon vcon-server key revoke "$id" --config $CONFIG
done
rm -r ~/fleet
```

Turn the inventory off: take the table out, which step 2 wrote at the
end of the file, and restart. The route is then a path no route serves;
`instance.id` stays, so the server keeps its id if the inventory is turned
on again.

```sh
sudo sed -i '/^\[fleet\]$/,$d' $CONFIG
```

Under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl restart vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Or, without systemd:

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
…
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

At last, let `curl` trust public certificates again:

```sh
unset CURL_CA_BUNDLE
```

## Next

- [Operator listener](@/docs/operator-listener.md): keep the inventory off the address that the public reaches.
- [Operations](@/docs/operations.md): what to look at on each server once a week.
- [HTTP API](@/docs/http-api.md#inventory): every member of the inventory.
