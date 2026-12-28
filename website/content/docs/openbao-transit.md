+++
title = "Keep the root key in OpenBao or Vault"
description = "Let a service for secrets guard the key that opens everything: move it out of the file on the server into OpenBao or HashiCorp Vault, check it, back it up, and move it back."
weight = 26

[extra]
group = "how-to"
+++

Everything the server stores opens with one key, and by default that [master key](@/docs/glossary.md#master-key) is a
file on the server. Whoever gets that file and the data, or a backup, can read all of it.

If you run [OpenBao](https://openbao.org/) or [HashiCorp Vault](https://developer.hashicorp.com/vault), the key can be
there instead. It never leaves the service. The server asks the service each time it must open something:

```text
$ vcon-server rekey master --to-backend openbao-transit | jq -c '{backend, key, moved}'
{"backend":"openbao-transit","key":"openbao-transit:transit/vcon-server","moved":true}
```

| Question | Master key in a file | Key in OpenBao or Vault |
|---|---|---|
| What does a thief of the disk or a backup need? | the file too, and it may be on the same disk | a token of the service too. You can revoke it, and the service can log each use |
| What if the service does not answer? | no matter | the server does not start, and opens no [tenant](@/docs/glossary.md#tenant) that is closed |
| What do you have to guard? | a copy of the file | the service and its own backup. **If its key is lost, so is everything here** |

**Use it if you run such a service already** and look after it well. Do not set one up only for vcon-server: a copy of
the master key file in a safe is simpler.

The service is asked when the server starts, when a command opens the data, when a tenant is made, and when a tenant is
opened or gets a new key. To store or read a [vCon](@/docs/glossary.md#vcon) asks nothing of it. The page on security has
a table of [what each theft gives](@/docs/security.md#what-each-theft-gives).

The commands on this page are for OpenBao. **With Vault,** write `vault-transit` for `openbao-transit`, `vault` for `bao`,
and `VAULT_ADDR`, `VAULT_CACERT` and `VAULT_TOKEN` for the three `BAO_` variables. The page is tested with OpenBao 2.7.4,
and the server with OpenBao 2.7.4 and Vault 2.2.2. This works only with the [catalogs](@/docs/glossary.md#catalog) in the
data directory: with the [catalogs in PostgreSQL](@/docs/postgres-catalog.md) it is refused.

## Before you start

- **The server** from [getting started](@/docs/getting-started.md), and the shell variable `$MONITOR` of that page.
- **An OpenBao or Vault server** that this host reaches over TLS, unsealed,
  with the file of the certificate authority that signed its certificate.
  Plain HTTP is refused unless the table sets `allow_http = true`, and
  even then only for a test service on this machine
  ([plain HTTP](@/docs/configuration.md#plain-http-to-a-test-service)). With
  [`tls.profile = "cnsa2"`](@/docs/cnsa2-tls.md) the service must speak TLS
  1.3 with ML-KEM-1024 and have an ML-DSA-87 certificate; this was not
  tested with OpenBao or Vault.
- **A token on that service** that may enable a secrets engine, write a
  policy and make a token, in `BAO_TOKEN`, with `BAO_ADDR` and
  `BAO_CACERT` set for the `bao` command. Run the service's steps from a
  host that has `bao`; this page runs them on the server's host.
- **A backup** of the data directory and the master key file, as in
  [back up and restore](@/docs/backup-and-restore.md). The move rewrites
  `server.sqlite`; the backup is the way back if the service's key is lost.
- **Changes on other systems:** on the service, the transit engine, a key,
  a policy and a token. Nothing changes on clients: the server keeps its
  address, certificate and API keys.
- **The server stopped** for the move, so plan the minutes it takes. One
  shell for the steps: later steps use variables that earlier steps set.

## A development server, for this page's test only

To try this page without a service of your own, start a development server of OpenBao. A development server keeps everything in memory and loses its keys
when it stops: never keep data under one. With a server of your own, skip
to [make the key and the token](#make-the-key-and-the-token).

<!-- docs-test: only openbao -->
```sh
BAO_VERSION=2.7.4
case "$(uname -m)" in
  x86_64) BAO_ARCH=amd64 BAO_SHA256=07da74902ea02b35acf06dd5e446e02fd8dd982f82ca06a0ae6c4e27a38d0cd4 ;;
  aarch64) BAO_ARCH=arm64 BAO_SHA256=983ce6e4c9bc431d2f8767f72286bb4989859c3526ecc30c529d2c36a7c098b8 ;;
esac
BAO_TAR="openbao_${BAO_VERSION}_linux_${BAO_ARCH}.tar.gz"
curl -fsSL --retry 5 --retry-all-errors -O "https://github.com/openbao/openbao/releases/download/v$BAO_VERSION/$BAO_TAR"
echo "$BAO_SHA256  $BAO_TAR" | sha256sum -c
tar -xzf "$BAO_TAR" bao
sudo install -m 0755 bao /usr/local/bin/bao
bao version | cut -d' ' -f1-2
```

```text
openbao_2.7.4_linux_<arch>.tar.gz: OK
OpenBao v2.7.4
```

<!-- docs-test: only openbao -->
```sh
BAO_TOKEN=$(openssl rand -hex 16)
sudo install -d -m 0700 /var/lib/openbao-dev
sudo systemd-run --unit=openbao-dev /usr/local/bin/bao server -dev -dev-tls \
  -dev-tls-cert-dir=/var/lib/openbao-dev -dev-root-token-id="$BAO_TOKEN" -dev-listen-address=127.0.0.1:8200
timeout 60 sh -c 'until sudo test -s /var/lib/openbao-dev/vault-ca.pem; do sleep 1; done'
sudo install -m 0444 /var/lib/openbao-dev/vault-ca.pem /usr/local/share/openbao-dev-ca.pem
export BAO_ADDR=https://127.0.0.1:8200 BAO_CACERT=/usr/local/share/openbao-dev-ca.pem BAO_TOKEN
timeout 60 sh -c 'until bao status >/dev/null 2>&1; do sleep 1; done' && echo unsealed
```

```text
Running as unit: openbao-dev.service<words>
unsealed
```

## Make the key and the token

Enable the transit engine at `transit`, if it is not there yet:

```sh
bao secrets enable transit
```

```text
Success! Enabled the transit secrets engine at: transit/
```

Make the key, of the type `aes256-gcm96`: the server binds each wrapped key
to what it is for with the engine's associated data, which needs an AEAD
key.

```sh
bao write -format=json -f transit/keys/vcon-server type=aes256-gcm96 \
  | jq -c '.data | {name, type}'
```

```text
{"name":"vcon-server","type":"aes256-gcm96"}
```

Write a policy that may only encrypt and decrypt with that key. With no
`create` capability, a request for a key that is not there is refused,
not answered with a new key:

```sh
printf '%s\n' 'path "transit/encrypt/vcon-server" { capabilities = ["update"] }' \
  'path "transit/decrypt/vcon-server" { capabilities = ["update"] }' | bao policy write vcon-server -
```

```text
Success! Uploaded policy: vcon-server
```

Make the server's token with that policy, and keep it in a file only the
`vcon` account reads. The server reads the file at each request to the
service and never renews the token. This token is periodic: it stops
working once a period of 32 days passes without a renewal, so renew it
before then (`bao token renew` with the token, from a timer), or have an
OpenBao Agent's auto-auth write the token to this file in its place.

```sh
bao token create -orphan -policy=vcon-server -period=768h -field=token \
  | sudo install -m 0400 -o vcon -g vcon /dev/stdin /etc/vcon-server/bao.token
sudo install -m 0444 "$BAO_CACERT" /etc/vcon-server/bao-ca.pem
sudo stat -c '%a %U %n' /etc/vcon-server/bao.token /etc/vcon-server/bao-ca.pem
```

```text
400 vcon /etc/vcon-server/bao.token
444 root /etc/vcon-server/bao-ca.pem
```

## Add the backend's table

The check below and the move after it run only with the server stopped:

```sh
sudo systemctl stop vcon-server
```

Add the `[key_wrap.openbao-transit]` table at the end of the
configuration: the service's address, the key, the token's file and the
certificate authority's file. With the table alone, the master key file
still holds the root:

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
printf '\n[key_wrap.openbao-transit]\naddress = "%s"\nkey = "vcon-server"\ntoken_file = "/etc/vcon-server/bao.token"\nca_file = "/etc/vcon-server/bao-ca.pem"\n' \
  "$BAO_ADDR" | sudo tee -a $CONFIG >/dev/null
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

The table also takes `mount`, where the engine is mounted (`transit`
unless set), and `timeout`, the seconds one request may take (`10` unless
set); see [configuration](@/docs/configuration.md).

## Move the root

Move the root, and every tenant key under it, a pending one too:

```sh
sudo -u vcon vcon-server rekey master --to-backend openbao-transit --config $CONFIG \
  | jq -c '{backend, key, moved, tenants}'
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
{"backend":"openbao-transit","key":"openbao-transit:transit/vcon-server","moved":true,"tenants":<the number of tenants>}
```

The service wrapped a new root, which the move wrote to `registry.key.next`
first; it then copied `server.sqlite` under the new root, wrapped every
tenant key again in the copy, put the copy in place and renamed the root's
file to `registry.key`. A move stopped at any point is finished by running
the same command again; one run after the move is complete changes nothing
and says `"moved":false`. A service that cannot be reached, or refuses,
stops the move before anything changes.

```sh
sudo ls /var/lib/vcon-server | grep registry
```

```text
registry.key
```

## Point the configuration at the backend

Name the backend in a `[key_wrap]` table, and take `master_key` out: with a
key backend it is refused, as a second root. If the configuration has a
`[key_wrap]` table already, put `backend = "openbao-transit"` in it in
place of the new table.

```sh
sudo sed -i -e '/^master_key = /d' \
  -e 's/^\[key_wrap\.openbao-transit\]$/[key_wrap]\nbackend = "openbao-transit"\n\n&/' $CONFIG
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

Start the server. `systemctl start` returns before the server listens, so
the second command waits until it answers:

```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health \
  -H "Authorization: Bearer $MONITOR"
```

```text
answering
{"status":"ok"}
```

## Back up after the move

A backup made before the move opens only under the old master key. Make a
new one. It names the service's key, and the versions of that
key, that the copy needs to open:

```sh
sudo install -d -m 0700 -o vcon -g vcon /backup/vcon-server
BACKUP=/backup/vcon-server/data-$(date -u +%Y%m%dT%H%M%SZ)
sudo -u vcon vcon-server backup "$BACKUP" --config $CONFIG \
  | jq -c '{backend, key, key_versions, not_copied}'
```

```text
vcon-server: warning: this backup is not sealed: <what that means, and where to read on>
{"backend":"openbao-transit","key":"openbao-transit:transit/vcon-server","key_versions":[1],"not_copied":[]}
```

`backup` opened the copy with the service's key before it answered. Check
it once more with a configuration that names the copy, as a restore would
open it:

```sh
sudo sed "s|^data_dir = .*|data_dir = \"$BACKUP\"|" $CONFIG \
  | sudo install -m 0400 -o vcon -g vcon /dev/stdin /etc/vcon-server/backup-check.toml
sudo -u vcon vcon-server check --config /etc/vcon-server/backup-check.toml \
  | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

The backup opens only while the service keeps the key: back up the
service's own storage too, as its documentation says, and keep that backup
apart from this one, since the two together open the data. [Back up and restore](@/docs/backup-and-restore.md)
has the restore.

## Who may open a backup

A backup holds `registry.key`, the root key as the service wrapped it. It
is not readable alone. It opens for whoever also may decrypt with the
service's key, from any host that reaches the service. **Keep the two
rights in different hands:** no one who can read the backups holds a token
that may decrypt, and no one who administers the service can read the
backups.

- **On the backup storage:** the service account writes, and a backup
  operator reads and deletes. Neither the server's token file nor the
  configuration's other secret files go there.
- **On the service:** only the server's token may decrypt. The policy above
  gives it one key and two operations. A person who watches or rotates the
  key needs neither of them:

  ```hcl
  # For the operator of the key: rotates it and reads its versions, and
  # can open nothing.
  path "transit/keys/vcon-server"        { capabilities = ["read"] }
  path "transit/keys/vcon-server/rotate" { capabilities = ["update"] }
  path "transit/decrypt/vcon-server"     { capabilities = ["deny"] }
  path "transit/export/*"                { capabilities = ["deny"] }
  ```

  Whoever writes the service's policies can give themselves any right, so
  that person has no access to the backups either.

- **For a restore on another host:** make a token with the server's policy
  for that restore, with a short life, and revoke it afterwards.
- **Turn on the service's audit log.** The server cannot see who opens a
  copy; the service records each `transit/decrypt/vcon-server` request. One
  that the server did not make is someone opening a copy.

## What opens an old backup

A backup opens with the key version that wrapped its root, for as long as
the service decrypts with that version. **`rekey master` does not protect
older backups:** it gives the live data a new root, and an older backup
keeps its own `registry.key`. Neither does rotating the service's key,
which keeps every older version. So a vCon [purged](@/docs/glossary.md#purge) or erased since is still
in the backups made before, readable for whoever may decrypt.

What each choice costs:

| Choice | The backups under the key | What was purged or erased since |
|---|---|---|
| Keep the service's key with every version | open, for a restore | readable in them, for whoever may decrypt |
| Delete the key, or trim a version they need | never open again, for anyone | unreadable in them |

**Keep the key, and every version a backup needs, until the last such backup
has expired and is destroyed.** Only then trim or delete it.

To close the backups earlier, destroy them. Where a copy may be out of reach, take
the key away from them instead:

1. **List the backups first**, and the key each needs. `backup`
   prints it, in `key` and `key_versions`: keep that line with the backup.
   For an older backup, read the version in its `registry.key`. It needs
   that one, `v1` here, and may need every version up to the newest at the
   time it was made.

   ```sh
   sudo sh -c 'for f in /backup/vcon-server/*/registry.key; do echo "$f $(grep -ao "vault:v[0-9]*" "$f")"; done'
   ```

   ```text
   /backup/vcon-server/data-<time>/registry.key vault:v1
   ```

2. **Move the live data to a new key.** The live root and tenant keys are
   under old versions too, and this release does not wrap them again under
   a newer version of the same key. [Move back to a master key
   file](#move-back-to-a-master-key-file), then
   [move the root](#move-the-root) to a transit key with a new name, and
   make a new backup.
3. **Then delete the old key** on the service, and the master key file used
   on the way.

Every backup under the old key is then unreadable for good, for you as
well. That is the aim when you destroy data, and the loss of every such
backup when it is a mistake: nothing brings a deleted key or a trimmed
version back, and a key made again under the same name is another key, which
opens none of them. Each backup names every version it
needs. Raising `min_decryption_version` stops decryption too, but
whoever administers the key can lower it again, so it destroys nothing; it
stops the live server as well while its keys are under an older version.

## Destroy the old master key

The data no longer opens under the master key file, but a backup made
before the move still does. Destroy the file, and every copy of it, once
the backups made before the move are no longer needed:

```sh
sudo shred -u /etc/vcon-server/master.key && echo destroyed
```

```text
destroyed
```

## Rotate the service's key

A rotation does not close older backups: see
[what opens an old backup](#what-opens-an-old-backup).

`bao write -f transit/keys/vcon-server/rotate` makes a new version of the
key. The keys the server wraps after it (a new tenant, a tenant key
rotation, a move) use the new version, and every older version still
decrypts. This release has no command that wraps every key again under the
newest version, so do not raise the key's `min_decryption_version` or trim
its versions: the keys still under an older version would no longer
unwrap, and the data under them would not open.

## Repair a backup made by 0.6.2 to 0.6.4

A backup that `vcon-server backup` of 0.6.2, 0.6.3 or 0.6.4 made needs one
more file, `registry.key`, to open: `check` with a configuration that names
the backup, as above, says
`registry.key is missing`. A copy made with `tar`, `cp` or a filesystem
snapshot holds the file.

The file adds no secret in clear to the backup, but with it the backup
opens for whoever may decrypt with the service's key: see
[who may open a backup](#who-may-open-a-backup). Copy it on the host, as
root, straight into the backup. Do not send it by mail or a ticket, and
leave no other copy behind. Keep it mode 0600: a file that other users may
read is refused.

The file is still in the data directory the backup was made of, and does
not change until the root key moves again. **Copy it into each such backup
now, before the next `rekey master`:** that command replaces or removes the
file, and a backup made before it then cannot be repaired. `$BACKUP` is the
backup's directory:

```sh
sudo install -m 0600 -o vcon -g vcon /var/lib/vcon-server/registry.key "$BACKUP/registry.key"
```

Check the backup, as above. With the wrong `registry.key`, `check` says
that the master key is not the one `server.sqlite` was made under. With no
copy of the file left anywhere, the backup cannot be opened: make a new
backup of the running server.

## Move back to a master key file

To stop using the service, move the root to a new master key file. The
service must still decrypt with the key. Stop the server, make the file,
and move the root to it:

```sh
sudo systemctl stop vcon-server
MOVED_MASTER=/etc/vcon-server/master-$(date -u +%Y%m%dT%H%M%SZ)-moved.key
head -c 32 /dev/urandom | sudo -u vcon tee "$MOVED_MASTER" >/dev/null
sudo chmod 0400 "$MOVED_MASTER"
sudo -u vcon vcon-server rekey master --to-backend file --new-master "$MOVED_MASTER" --config $CONFIG \
  | jq -c '{backend, moved, tenants}'
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
{"backend":"file","moved":true,"tenants":<the number of tenants>}
```

The move removed `registry.key`. Name the file in `master_key`, take the
`backend` line out, check, and start the server:

```sh
sudo sed -i -e '/^backend = "openbao-transit"$/d' -e "1i master_key = \"$MOVED_MASTER\"" $CONFIG
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}'
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
{"problems":0}
answering
```

Back up the new master key file as [getting started](@/docs/getting-started.md)
says. The `[key_wrap.openbao-transit]` table may stay: with no `backend`
line, it is read and not used.

## When a step fails

A refusal of the service reads the same in each place, after what was
being done: `the key backend cannot be used:` for `rekey master`, and
`the registry cannot be opened: the registry's root key (registry.key):`
for a start or any other command.

- **`the key backend is unavailable: openbao-transit at <address>: <cause>`:**
  the service could not be reached, did not answer within `timeout`, or
  answered that it cannot serve now (`HTTP 503: Vault is sealed`, another
  HTTP 5xx, or `HTTP 429`). Nothing changed. Check the address, the
  certificate authority's file and the service's state, then run the step
  again. A server that cannot start for this reason exits 1; under systemd
  its restart policy starts it again.
- **`the key backend refused: openbao-transit at <address>: HTTP 403: <...> permission denied`:**
  the token is wrong, expired or revoked, or its policy does not allow the
  key; with the policy of this page, a key that is not there is refused
  this way too. Check the key's name in the table, or make a new token as
  in [make the key and the token](#make-the-key-and-the-token).
- **`the key backend refused: openbao-transit at <address>: HTTP 400: encryption key not found`:**
  the key the root was wrapped by is gone from the service, or the table
  names another mount. Name the mount in the table, or bring the key back
  on the service; without the key, the data opens only from a backup made
  before the move, with its master key file.
- **`the registry cannot be opened: reading /var/lib/vcon-server/registry.key failed: registry.key /var/lib/vcon-server/registry.key: other users may read or change the file (mode <mode>); ...`:**
  the file is held to the rule of a secret file, in the data
  directory and in a copy. Run
  `sudo chmod 600 /var/lib/vcon-server/registry.key`.
- **`the key backend refused: key_wrap.openbao-transit.token_file /etc/vcon-server/bao.token: other users may read or change the file (mode <mode>); ...`:**
  the token's file is held to the same rule as the master key file. Run
  `sudo chmod 0400 /etc/vcon-server/bao.token`.
- **`the registry cannot be opened: registry.key is missing: ...`:**
  `key_wrap.backend` names the service, and the file that holds the root is
  not there. If the data directory is a copy, or was restored from one,
  [copy the file into it](#repair-a-backup-made-by-0-6-2-to-0-6-4). If the
  root was never moved, or a move stopped part way, put `master_key` back,
  take the `backend` line out, and [move the root](#move-the-root).
- **`the registry cannot be opened: the registry's root key is wrapped by the key backend openbao-transit (registry.key), not by the master key file`:**
  the root was moved, and the configuration still names the master key
  file. [Point the configuration at the backend](#point-the-configuration-at-the-backend).
- **`configuration: master_key is set, but key_wrap.backend = "openbao-transit" holds the root key: ...`:**
  take the `master_key` line out.
- **`configuration: key_wrap.openbao-transit.address: "http://<...>" is plain HTTP; ...`:**
  use the service's `https://` address and its certificate authority's
  file.
- **`the key is wrapped under the key backend key <reference>, not under this backend's key`:**
  the table names another key, mount or kind than the one the root was
  moved to. Name that key again.

## Next

- [Back up and restore](@/docs/backup-and-restore.md): the restore, with the key in the service.
- [Revoke and rotate keys](@/docs/rotate-keys.md): new keys for the tenants.
- [Security](@/docs/security.md#what-each-theft-gives): what each theft gives, with and without the service.
