+++
title = "Revoke and rotate keys"
description = "Revoke an API key over HTTP or on the host, replace a key without a gap, and rotate a tenant's key and the master key, with every command and its output."
weight = 23

[extra]
group = "how-to"
+++

Two kinds of key need replacing from time to time:

- **API keys**, the bearer tokens that clients send. Revoking one refuses its
  next request. Replacing one is: make the new key, move the client to it,
  revoke the old one.
- **Encryption keys**: each tenant's key and the master key above them. A
  purge erases a version from the live system, but a copy made earlier (an
  old disk, a backup) still holds it. Rotating the keys and destroying the
  old ones makes those copies unreadable.

CI runs every command on this page against a live server, after
[getting started](@/docs/getting-started.md), and checks each answer.

## Before you start

- A running server, set up as in [getting started](@/docs/getting-started.md),
  with the tenant `acme`, and the certificate's copy for clients at
  `/usr/local/share/vcon-server/ca.pem`.
- One shell for every step: later steps use variables that earlier steps set.

```sh
URL=https://vcon.example.com:8443
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
OPS=$(sudo -u vcon vcon-server key create --operator --label rotate-ops --config $CONFIG | jq -r .token)
```

## Revoke a key over HTTP

Make a key to revoke, and keep its id and token. The id is the 16
hexadecimal digits after `vcs_` in the token, and is not secret:

```sh
CREATED=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label rotate-old --config $CONFIG)
OLD_ID=$(echo "$CREATED" | jq -r .id)
OLD_KEY=$(echo "$CREATED" | jq -r .token)
unset CREATED
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $OLD_KEY"
```

```text
200
```

`DELETE /admin/keys/{id}`, with the operator key, revokes it. The answer is
`204`:

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem -X DELETE "$URL/admin/keys/$OLD_ID" -H "Authorization: Bearer $OPS"
```

```text
HTTP/2 204
date: <date>
```

Its next request is refused with `401`:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $OLD_KEY"
```

```text
{"status":401,"title":"A valid bearer key is needed","type":"https://vcon-server.com/problems/unauthorized"}
```

A request already under way when the key is revoked finishes. Revoking it
again answers `204` too. The key list keeps the key, with the time it was
revoked:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/admin/tenants/$TENANT/keys" -H "Authorization: Bearer $OPS" \
  | jq -c --arg id "$OLD_ID" '.[] | select(.id == $id) | {label, revoked: (.revoked_at != null)}'
```

```text
{"label":"rotate-old","revoked":true}
```

Only an operator key may revoke at this address. A tenant key gets `403`
(one with `tenant_admin` revokes its own tenant's keys at
[`DELETE /tenant/keys/{id}`](@/docs/tenant-administration.md#list-and-revoke-the-tenant-s-keys)):

```sh
SPARE=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label rotate-spare --config $CONFIG | jq -r .token)
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem -X DELETE "$URL/admin/keys/$OLD_ID" -H "Authorization: Bearer $SPARE"
```

```text
403
```

## Revoke a key on the host

`vcon-server key revoke` does the same on the server's host, with the
server running or not. `key list` finds a key's id by its label:

```sh
SPARE_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG | jq -r 'select(.label == "rotate-spare") | .id')
sudo -u vcon vcon-server key revoke "$SPARE_ID" --config $CONFIG
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $SPARE"
```

```text
401
```

The server sees the change at its next request. `key revoke` prints nothing
and exits 0.

## Replace a key without a gap

A client keeps working while its key is replaced, when the new key exists
before the old one goes. A key is due for it before it
[expires](@/docs/operations.md#key-expiry); these are the keys that expire
within the warning period: 14 days in release 0.6.1, and since 0.6.2
`keys.expiry_warning_days`, 31 days by default. Since 0.6.1 the server
also warns of them, once a day in its log and as `vcon_keys_expiring_soon`
on `GET /metrics`; 0.6.0 does not warn. Set `DAYS` to the period your
server uses, here the default since 0.6.2:

```sh
DAYS=31
SOON=$(date -u -d "+$DAYS days" +%Y-%m-%dT%H:%M:%SZ)
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -c --arg soon "$SOON" 'select(.revoked_at == null and .expires_at != null and .expires_at < $soon) | {id, label, expires_at}'
```

Then:

1. Make the new key, with the same scopes and a label that says it replaces
   the old one. Here `CURRENT` stands for the client's old key, made first
   so that the page has one to replace, and `NEXT` is the new key:

   ```sh
   CURRENT=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label rotate-current-1 --config $CONFIG | jq -r .token)
   NEXT=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label rotate-current-2 --config $CONFIG | jq -r .token)
   ```

2. Give the client the new token, and check that the client uses it.
   `GET /key` shows which key a token is:

   ```sh
   curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/key" -H "Authorization: Bearer $NEXT" | jq -r .scopes[]
   ```

   ```text
   read
   ```

3. Revoke the old key. The [audit log](@/docs/audit-logs.md) records each
   request with the key that sent it, so a request still made with the old key
   shows there before you revoke it.

   ```sh
   CURRENT_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG | jq -r 'select(.label == "rotate-current-1") | .id')
   curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem -X DELETE "$URL/admin/keys/$CURRENT_ID" -H "Authorization: Bearer $OPS"
   curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $CURRENT"
   curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $NEXT"
   ```

   ```text
   204
   401
   200
   ```

## Rotate the tenant key and the master key

A purge erases a version from the live system. A copy made earlier still
holds its sealed file and its wrapped key, readable with the tenant key and
the master key of that time. Rotation gives the tenant a new key and the
server a new master key, then the old master key is destroyed. After that,
no copy taken before the rotation can be read. [Operations](@/docs/operations.md#key-rotation)
explains when to rotate. `check` shows how many purges wait for rotation.

The vCons on this page get their `uuid` from `uuid_v8`, the bash function
of [store your first vCon](@/docs/first-vcon.md#write-a-vcon): a version 8
uuid, as draft -05 asks:

```bash
uuid_v8() {
  local h u
  h=$(printf %s "$HOSTNAME" | sha1sum | cut -c1-16)
  u=$(printf '%012x8%03x%016x' "$(date +%s%3N)" $((RANDOM % 4096)) \
    $(((16#$h >> 2) & 0x3fffffffffffffff | 0x8000000000000000)))
  echo "${u:0:8}-${u:8:4}-${u:12:4}-${u:16:4}-${u:20:12}"
}
```

First store a vCon, to read back after the rotation:

```sh
WRITER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read --label rotate-writer --config $CONFIG | jq -r .token)
UUID=$(uuid_v8)
printf '{"vcon":"0.5.0","uuid":"%s","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550104"}],"dialog":[],"attachments":[],"analysis":[]}' \
  "$UUID" > rotate.vcon
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" --data-binary @rotate.vcon
```

```text
201
```

The rotation commands run only with the server stopped. Stop it, under
systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
```

Or, without systemd, with `vcon-server stop`, since 0.6.1 (with 0.6.0, press Ctrl-C in the server's terminal or send it SIGTERM):

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

A rotation command refuses while the server runs, with
`the data directory is in use; stop the server and any other command first`.

`check` reports, for each tenant, the purges made since its key was last
rotated:

```sh
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name != null) | {name, purges_awaiting_rotation}'
```

```text
{"name":"acme","purges_awaiting_rotation":0}
```

Rotate the key of each tenant with purges waiting. This page rotates acme's
to show the step. `rekey tenant` prints nothing:

```sh
sudo -u vcon vcon-server rekey tenant "$TENANT" --config $CONFIG
```

The master key rotation runs in steps, each checked before the next.
**Run one step at a time, and go on only when it printed what this page
shows.** A step that fails leaves the data under the key it was under: the
old master key until `rekey master` succeeds, the new one after it. Only
the last step destroys a key, and it refuses unless every step before it
succeeded.

Make a new master key file, under a name not used before, and check that
both key files are in place:

```sh
OLD_MASTER=$(sudo sed -n 's/^master_key = "\(.*\)"$/\1/p' $CONFIG)
NEW_MASTER=/etc/vcon-server/master-$(date -u +%Y%m%dT%H%M%SZ).key
head -c 32 /dev/urandom | sudo -u vcon tee "$NEW_MASTER" >/dev/null
sudo chmod 0400 "$NEW_MASTER"
sudo test -s "$OLD_MASTER" && sudo test -s "$NEW_MASTER" && echo "both key files are in place"
```

```text
both key files are in place
```

Rotate the master key to the new file. It prints the new key's id and what
to do next:

```sh
sudo -u vcon vcon-server rekey master --new-master "$NEW_MASTER" --config $CONFIG
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
{"master_key_id":"<new master key id>","next":"point master_key in the configuration at the new key file, start the server, then destroy every copy of the old master key"}
```

The warning is there when no sealed backup was made (since 0.7.0). With
[sealed backups](@/docs/sealed-backups.md#keys-over-time), `rekey master`
first lists those that need the old key, and those of `backup seal`, whose
need is not known. Then it stops and changes nothing. Keep the old key until
the last of them is gone, or give them up with `--acknowledge-backups`.

Until the configuration names the new key, the server and every command
refuse, because the data is now under the new key. This refusal is the
proof that the rotation happened:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server check --config $CONFIG
```

```text
vcon-server: the master key is not the one server.sqlite was made under
```

Point `master_key` at the new file, and check that every tenant and every
stored version opens under it. `CHECKED` keeps the result for the last
step:

```sh
sudo test -s "$NEW_MASTER" && sudo sed -i "s|^master_key = .*|master_key = \"$NEW_MASTER\"|" $CONFIG
CHECKED=$(sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}')
echo "$CHECKED"
```

```text
{"problems":0}
```

While the server is still stopped, back up the new master key and the data
directory (see [back up and restore](@/docs/backup-and-restore.md)). Then
start the server, under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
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

The vCon stored before the rotation reads back the same:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER" -o rotated.vcon
cmp rotated.vcon rotate.vcon && echo "the same bytes"
```

```text
the same bytes
```

### What becomes of the old master key

Every backup made before the rotation opens only under the old master key.
Decide what those backups are worth before the next step:

| Choice | The backups made before the rotation | What was purged before the rotation |
|---|---|---|
| Destroy every copy of the old key now | never open again, for anyone | unreadable in every copy |
| Keep one copy until the last of them has expired | open, for a restore | readable for whoever holds that key and a backup |

If you may need to restore one of them, keep one copy of the old key, away
from the server and from the backups, until the last backup that needs it
has expired and is destroyed. Then destroy that copy too. Since 0.6.5
`backup` prints `master_key_id`, the id of the key its copy needs. If the
rotation is there to make purged data unreadable, make a new backup first,
prove it by a [restore](@/docs/backup-and-restore.md#restore-the-data-directory)
and `check`, then destroy every copy of the old key now.

Destroy the old master key on this host, only if the configuration names the
new key, `check` found every tenant open under it, and the vCon read back the same.
Otherwise the step destroys nothing and says so; find the step that failed
in [when a step fails](#when-a-step-fails):

```sh
IN_USE=$(sudo sed -n 's/^master_key = "\(.*\)"$/\1/p' $CONFIG)
if [ "$IN_USE" = "$NEW_MASTER" ] && [ "$IN_USE" != "$OLD_MASTER" ] \
  && [ "$CHECKED" = '{"problems":0}' ] && cmp -s rotated.vcon rotate.vcon; then
  sudo rm "$OLD_MASTER" && echo "the old master key is destroyed"
else
  echo "nothing destroyed: a step above did not finish; keep $OLD_MASTER"
fi
sudo ls /etc/vcon-server
```

```text
the old master key is destroyed
ca.pem
cert.pem
key.pem
<new master key file>
vcon-server.toml
```

Then destroy the other copies of the old master key, now or when the last
data backup that needs one has expired, as decided above. Once none is left,
data purged before the rotation cannot be read from any copy taken before
it.

With the root key in OpenBao or Vault this step does not exist: `rekey
master` does not close the older backups, which open with the service's key
version of their time. What closes them is on
[what opens an old backup](@/docs/openbao-transit.md#what-opens-an-old-backup).

A rotation step that stops part way is finished by
running it again. The test suite also plays this procedure end to end with
the binary (`crates/vcon-server/tests/rotation.rs`).

With the [catalogs in PostgreSQL](@/docs/postgres-catalog.md), a preview,
the steps and the commands are the same. `rekey master` moves the
registry to the new key in one transaction of the database, so it changed
everything or nothing, and it is refused while a server or another command
holds the database. The copies that a rotation makes unreadable are then
the dumps and base backups of the database and the copies of the bucket.
The test suite plays the procedure on PostgreSQL too, in the same file.

## Move the registry root to a master key file

The registry root is the key at the top of the key hierarchy. In a master
key file, it wraps every tenant key; with OpenBao or Vault, the service
wraps a key of each tenant's own that wraps the tenant key. `rekey master --to-backend <backend>` moves the root,
and every tenant key under it, a pending one too, to the backend it names.

This section moves the root to a master key file, `--to-backend file`. Since
0.6.2 the root can also move to a key in the transit engine of OpenBao or
HashiCorp Vault, `--to-backend openbao-transit` or `vault-transit`: see
[keep the root key in OpenBao or Vault](@/docs/openbao-transit.md). The
other key backends, AWS KMS, Google Cloud KMS, Azure Key Vault and PKCS#11,
come in later releases, and their names are refused before anything is
read. With the root in a master key file, the move does what `rekey master`
does, and its line also says which backend holds the root, whether this run
moved the keys and how many tenants it moved.

Before you start:

- The steps of [rotate the tenant key and the master key](#rotate-the-tenant-key-and-the-master-key),
  done: `NEW_MASTER` names the master key file in use.
- No change on any other system: the master key file is on this host.
- A backup of the data directory and the master key file, as in
  [back up and restore](@/docs/backup-and-restore.md).

The move runs only with the server stopped. Stop it, under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
```

Or, without systemd, with `vcon-server stop`, since 0.6.1 (with 0.6.0, press Ctrl-C in the server's terminal or send it SIGTERM):

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

The name of a key backend that this release lacks is refused, and nothing
changes:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server rekey master --to-backend pkcs11 --new-master "$NEW_MASTER" --config $CONFIG
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
vcon-server: --to-backend pkcs11: this release moves the keys only to a master key file (--to-backend file) or to the transit engine of HashiCorp Vault or OpenBao (vault-transit, openbao-transit)
```

Make a new master key file, under a name not used before, and move the root
to it:

```sh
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

A run that stopped part way is finished by running the same command again.
A run after the move is complete changes nothing and says so:

```sh
sudo -u vcon vcon-server rekey master --to-backend file --new-master "$MOVED_MASTER" --config $CONFIG \
  | jq -c '{backend, moved}'
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
{"backend":"file","moved":false}
```

Point `master_key` at the new file, and check that every tenant opens under
it:

```sh
sudo test -s "$MOVED_MASTER" && sudo sed -i "s|^master_key = .*|master_key = \"$MOVED_MASTER\"|" $CONFIG
CHECKED=$(sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}')
echo "$CHECKED"
```

```text
{"problems":0}
```

Start the server, under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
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

Verify that the vCon stored before the move reads back the same:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER" -o moved.vcon
cmp moved.vcon rotate.vcon && echo "the same bytes"
```

```text
the same bytes
```

Then back up the new master key file, and destroy the one before it, only
if the configuration names the moved key, `check` found every tenant open
under it, and the vCon read back the same:

```sh
IN_USE=$(sudo sed -n 's/^master_key = "\(.*\)"$/\1/p' $CONFIG)
if [ "$IN_USE" = "$MOVED_MASTER" ] && [ "$IN_USE" != "$NEW_MASTER" ] \
  && [ "$CHECKED" = '{"problems":0}' ] && cmp -s moved.vcon rotate.vcon; then
  sudo rm "$NEW_MASTER" && echo "the master key before the move is destroyed"
else
  echo "nothing destroyed: a step above did not finish; keep $NEW_MASTER"
fi
```

```text
the master key before the move is destroyed
```

Destroy every other copy of it, now or once the last data backup that needs
it has expired:
[what becomes of the old master key](#what-becomes-of-the-old-master-key).

The test suite plays the move with the binary
(`crates/vcon-server/tests/commands.rs`) and on PostgreSQL
(`crates/vcon-server/tests/serve.rs`).

## When a step fails

- **A `curl` error, or `401`, `403` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`the data directory is in use; stop the server and any other command first`:**
  a rotation command was run while the server, or another command that
  runs alone, holds the data directory. Stop the server, as in
  [rotate the tenant key and the master key](#rotate-the-tenant-key-and-the-master-key),
  and run the command again.
- **`the master key is not the one server.sqlite was made under`, from the
  server or any command:** the configuration's `master_key` names a file
  other than the key the data is under. After `rekey master`, point
  `master_key` at the new file.
- **A rotation command was interrupted:** run the same command again; it
  finishes the rotation. Until then the server refuses to start, and
  `vcon-server check` names the tenants whose rotation is part way.
- **`both key files are in place` was not printed, or `tee` said `No such
  file or directory`:** the new key file was not made, often because its
  directory is wrong. Nothing changed and the old master key is still the
  one in use. Make the file again in an existing directory.
- **`<n> sealed backup(s) open only with the root key this would replace, or may need it`:**
  nothing was changed (since 0.7.0). Keep a copy of the old master key for as
  long as those backups, and run the command again with
  `--acknowledge-backups`.
- **`rekey master` printed another error:** the data is still under the old
  master key. Do not change `master_key`; fix the cause and run it again.
- **`check` printed an error or a problem after `master_key` was changed:**
  if `rekey master` succeeded, the data is under the new key; make
  `master_key` name that file. Keep both key files until `check` prints
  `{"problems":0}`.
- **`nothing destroyed: a step above did not finish`:** the last step found
  the configuration naming another key, no successful `check`, or a vCon
  that did not read back. Both key files are kept. Find the step that did
  not print what this page shows, finish it, then run the last step again.
- **`--to-backend <name>: this release moves the keys only to a master key file (--to-backend file) or to the transit engine of HashiCorp Vault or OpenBao (vault-transit, openbao-transit)`:**
  the name is a key backend that a later release brings. Nothing changed.
  Move the root with `--to-backend file`.
- **`--to-backend <name> is not a key backend`:** the name is misspelled.
  The message lists the names; this release takes `file`, and since 0.6.2
  `openbao-transit` and `vault-transit`.
- **`the registry's root key is wrapped by the key backend <kind> (registry.key), not by the master key file`:**
  the data directory, or the PostgreSQL registry (`vcon.registry_key`), was
  moved to a key backend. With `openbao-transit` or `vault-transit`, name it
  in `key_wrap.backend` as
  [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md#point-the-configuration-at-the-backend)
  says. With another backend, a later release made the move: run it, and
  move the root back with `--to-backend file`.
- **The old key still works after its replacement was made:** making a key
  revokes no other key. Revoke the old one, as in
  [replace a key without a gap](#replace-a-key-without-a-gap).

## Clean up

Revoke the keys this page made:

```sh
sudo -u vcon vcon-server key list --config $CONFIG | jq -r 'select(.label | startswith("rotate-")) | select(.revoked_at == null) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $NEXT"
```

```text
401
```
