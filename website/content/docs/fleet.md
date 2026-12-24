+++
title = "Read several servers as a fleet"
description = "Since 0.6.2: turn on each server's inventory, give it a key of the inventory scope, and read every server at once with vcon-server fleet inventory: which servers share an archive, and the keys, certificates, catalogs, purges and releases that need attention."
weight = 38

[extra]
group = "how-to"
+++

Since 0.6.2. An operator who runs more than one vcon-server, one per region,
per customer or a canary beside production, reads each one alone today:
one `check`, one key list, one `/metrics` at a time. This page turns on
each server's **inventory**, a JSON object that says what the server runs
and what needs attention on it, and reads every server's at once with
`vcon-server fleet inventory`.

The inventory is in the release binaries, which are built with the cargo
feature `fleet`, and it is off until the configuration turns it on. A
build without the feature refuses `fleet.inventory = true` at start, and
its `fleet inventory` exits 1 with `this build has no fleet support`.
Release 0.6.1 has neither: it refuses a `[fleet]` table as an unknown key.

What the command reports is each server's own claim about itself. It
shows a server that says it runs an old release or has a key about to
expire; it cannot show a server that lies. Nothing it reads holds a
tenant's name, a key's label, a token, a uuid or any content of a vCon.

CI runs every command on this page against a live server, after
[getting started](@/docs/getting-started.md), with that one server as the
whole fleet.

## Before you start

- **A running server** set up as [getting started](@/docs/getting-started.md)
  leaves it: its configuration in `/etc/vcon-server/vcon-server.toml`, and
  the certificate authority's copy for clients in
  `/usr/local/share/vcon-server/ca.pem`. For each further server, the same
  steps run on its host.
- **A shell on each server's host**, with `sudo`. The configuration changes
  and the server restarts, so every request waits or fails for the seconds
  the restart takes.
- **A machine that reaches each server's operator listener**: the address
  in `operator.listen` on a server with an
  [operator listener](@/docs/operator-listener.md), else the address in
  `listen`. The inventory is served only where operator keys are served.
- One shell for the steps: later steps use variables that earlier steps set.

## Steps

1. Set the variables the steps use:

   ```sh
   CONFIG=/etc/vcon-server/vcon-server.toml
   CA=/usr/local/share/vcon-server/ca.pem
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
   timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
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

4. Make a key of the `inventory` scope. It reads the inventory and nothing
   else: no other `/admin/` route, no metrics and no vCon. Like every
   operator key it is made on the server's host only:

   ```sh
   KEY_FLEET=$(sudo -u vcon vcon-server key create --operator --scope inventory --label fleet-inventory --expires-days 90 --config $CONFIG | jq -r .token)
   ```

## Check it

The key reads the inventory:

```sh
curl -sS --cacert $CA "$URL/admin/inventory" -H "Authorization: Bearer $KEY_FLEET" \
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
KEY_ADMIN=$(sudo -u vcon vcon-server key create --operator --label fleet-admin --config $CONFIG | jq -r .token)
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/admin/inventory" -H "Authorization: Bearer $KEY_ADMIN"
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/admin/tenants" -H "Authorization: Bearer $KEY_FLEET"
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
ca = "$CA"
EOF
```

A `[[server]]` table for each server: `name`, your name for it (letters,
digits, `.`, `_` and `-`); `url`, its operator listener, `https://`, a host
and a port; `key_file`; and `ca`, the certificates to trust for it (the
system's when absent). A top-level `tls_profile` sets the algorithms of
every connection, `hybrid` unless named, and since 0.7.1 a top-level
`allow_classical_tls = false` refuses a server without a post-quantum key
exchange. Then read them all with
`vcon-server fleet inventory`, since 0.6.2:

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

- **`unknown field `fleet``** at start: the release is 0.6.1 or earlier.
  Take the table out, or [upgrade](@/docs/upgrading.md).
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
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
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
