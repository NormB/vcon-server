+++
title = "Back up and restore"
description = "Back up the server while it runs, every night if you like, test that the copy opens, and restore it: what comes back, what is lost, and what you must do again."
weight = 24

[extra]
group = "how-to"
recording_law = true
+++

A backup is two things. Keep them in two places:

| What | Where it is | When to copy it |
|---|---|---|
| The data directory, with every [vCon](@/docs/glossary.md#vcon), key and log | `/var/lib/vcon-server` | every night, while the server runs |
| The [master key](@/docs/glossary.md#master-key), a small file | `/etc/vcon-server/master.key` | once, and again after each [key rotation](@/docs/rotate-keys.md) |

The data is encrypted, and only the master key opens it. **Without the master key every backup is lost.** Whoever
has both can read everything. So give them to different people, or at least to different disks.

One command makes the copy:

```text
$ sudo -u vcon vcon-server backup /backup/vcon-server/data-1 --config /etc/vcon-server/vcon-server.toml
{"backend":"file","master_key_id":"7a4a10cebd6bd6e8","not_copied":[],"tenants":1,"tries":1,"versions":2}
```

It also prints a warning, which is explained [below](#back-up-the-data-directory).

This page has two halves. The first makes a backup, tests it, and repeats it every night. The second
[restores it](#restore-the-data-directory). **To restore takes the whole server back to the time of the backup,** so
on a server with real data, read the second half and do not try it out.

Three other cases have a page or a part of their own:

- the [root key is in OpenBao or Vault](@/docs/openbao-transit.md), and there is no master key file;
- the objects are [in an S3 bucket](#objects-in-an-s3-bucket);
- the backup must not open for somebody who takes over the server: [seal it to a custodian](@/docs/sealed-backups.md).

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

The key stores and deletes one vCon, so that you can see what a restore does:

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
KEY=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read \
  --scope delete --label backup-app --config $CONFIG | jq -r .token)
```

Store a vCon, so that the backup holds one this page can look for:

```sh
UUID=01a2b7e8-b301-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
cat > backup.vcon <<EOF
{"vcon": "0.5.0", "uuid": "$UUID",
 "created_at": "2026-10-27T12:00:00Z", "parties": [{"tel": "+15555550105"}]}
EOF
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @backup.vcon
```

```text
201
```

## Back up the master key

Back up the master key when it is made and after each rotation, to storage
that does not hold the data backups. The configuration names the file. Label
the copy with the key's id, the first 16 hexadecimal digits of its SHA-256:

```sh
MASTER=$(sudo sed -n 's/^master_key = "\(.*\)"$/\1/p' $CONFIG)
MASTER_ID=$(sudo sha256sum "$MASTER" | cut -c1-16)
echo "$MASTER_ID"
```

```text
<master key id>
```

Copy it there. `/srv/key-copies` stands for that storage, such as a drive
kept offline:

```sh
sudo install -D -m 0400 "$MASTER" "/srv/key-copies/vcon-server-master-$MASTER_ID.key"
sudo sha256sum "/srv/key-copies/vcon-server-master-$MASTER_ID.key" | cut -c1-16
```

```text
<master key id>
```

The two ids match. Keep a list of every copy, so that each one can be found
and destroyed after a rotation, once the last data backup that needs it has
expired ([what each choice costs](@/docs/rotate-keys.md#what-becomes-of-the-old-master-key)).

## Back up the data directory

`vcon-server backup` writes a copy of the data directory to a new directory
while the server runs. Run it as the service account. The directory it
names must not exist yet, and the service account must be able to write the
directory that holds it. `/backup` stands for your backup storage:

```sh
sudo install -d -m 0700 -o vcon -g vcon /backup/vcon-server
BACKUP=/backup/vcon-server/data-$(date -u +%Y%m%dT%H%M%SZ)
sudo -u vcon vcon-server backup "$BACKUP" --config $CONFIG
```

```text
vcon-server: warning: this backup is not sealed: <what that means, and where to read on>
{"backend":"file","master_key_id":"<master key id>","not_copied":<other files>,"tenants":<tenants>,"tries":1,"versions":<versions>}
```

The warning says that this copy is a plain one: see
[seal backups to a custodian](@/docs/sealed-backups.md).

It copies each [catalog](@/docs/glossary.md#catalog) as one commit left it, then every file the copy names.
Requests and the purge sweep go on meanwhile. It then opens the
copy, as a server started on it would, and fails if it does not open.
`master_key_id` is the id of the master key the copy opens with: keep that
key for as long as the copy. With the root key in OpenBao or Vault, `key` and
`key_versions` name the service's key and its versions instead.
`not_copied` lists files in the data directory that the server did not make
and the copy does not hold. It is `[]` unless another program wrote there,
such as DuckDB run as `vcon`, whose home the data directory is and which
keeps a `.duckdb` in it. The copy is mode `0700`, holds
nothing readable without the master key, and does not hold the master key:

```sh
sudo stat -c '%a %U' "$BACKUP"
sudo ls "$BACKUP"
```

```text
700 vcon
server.sqlite
tenants
```

A target the service account cannot write is refused, and nothing is
copied:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server backup /root/data-copy --config $CONFIG
```

```text
vcon-server: warning: this backup is not sealed: <what that means, and where to read on>
vcon-server: the backup could not be written, or the data could not be read
```

## Test the backup

A backup that was never opened is a hope. `check --restored` reads the copy as a server would, opens every vCon
in it, and changes nothing on the server, which goes on running:

```sh
sudo -u vcon vcon-server check --restored "$BACKUP" --config $CONFIG \
  | jq -c 'select(.name == null) | {tenants, problems}'
```

```text
{"tenants":<tenants>,"problems":0}
```

Only the master key comes from this server. So this shows that the data is whole. It does not show that you
still have the copy of the master key. For that, do the same on another machine now and then: with the backup, the
copy of the key, and a configuration that names it.

## Back up every night

This job makes a backup, tests it, and deletes copies that are older than 14 days. If a step fails, it stops
there and deletes nothing. The names of its copies end in `-nightly`, so none is that of a copy you make by hand.
It is written for systemd:

<!-- docs-test: only systemd -->
```sh
sudo tee /usr/local/sbin/vcon-server-backup >/dev/null <<'EOF'
#!/bin/sh
# Backs up vcon-server's data directory, tests the copy, and deletes old copies.
set -eu
dir=/backup/vcon-server
new=$dir/data-$(date -u +%Y%m%dT%H%M%SZ)-nightly
config=/etc/vcon-server/vcon-server.toml
vcon-server backup "$new" --config "$config"
vcon-server check --restored "$new" --config "$config"
find "$dir" -mindepth 1 -maxdepth 1 -name 'data-*' -mtime +14 -exec rm -r {} +
EOF
sudo chmod 0755 /usr/local/sbin/vcon-server-backup
```

The service runs it as `vcon`. The timer starts it at half past two, or after the next boot if the machine
was off then:

<!-- docs-test: only systemd -->
```sh
sudo tee /etc/systemd/system/vcon-server-backup.service >/dev/null <<'EOF'
[Unit]
Description=Back up vcon-server

[Service]
Type=oneshot
User=vcon
LimitMEMLOCK=infinity
ExecStart=/usr/local/sbin/vcon-server-backup
EOF
sudo tee /etc/systemd/system/vcon-server-backup.timer >/dev/null <<'EOF'
[Unit]
Description=Back up vcon-server every night

[Timer]
OnCalendar=*-*-* 02:30
Persistent=true

[Install]
WantedBy=timers.target
EOF
sudo systemctl daemon-reload
sudo systemctl enable --now vcon-server-backup.timer 2>/dev/null
```

Do not wait for the night. Start it once by hand:

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server-backup.service && echo "backup made and tested"
```

```text
backup made and tested
```

- `journalctl -u vcon-server-backup` shows what each run printed, and `systemctl list-timers` when the next
  one is.
- **Take the copies off this machine.** On the same disk they are lost with it. They are ordinary files,
  unreadable without the master key, so any backup program can carry `/backup/vcon-server` away.
- **How long to keep them.** A backup still holds what is deleted later. So a backup of 14 days keeps a deleted
  vCon for up to 14 days more. Choose the number with that in mind.
- Have your monitoring look for a failed `vcon-server-backup.service`. A backup that stopped months ago is
  found out on the worst day.

## Change something after the backup

From here on the page restores. See the warning at the top.


Delete the vCon, and revoke the key, so the restore has something to bring
back:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY"
KEY_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -r 'select(.label == "backup-app") | .id')
sudo -u vcon vcon-server key revoke "$KEY_ID" --config $CONFIG
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY"
```

```text
204
401
```

## Restore the data directory

Restore with the server stopped, under the master key that was current when
the backup was taken. Stop it, under systemd:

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

Before anything is restored, export the [audit log](@/docs/glossary.md#audit-log) of each tenant whose data
you restore. The restore takes the records made since the backup with it,
and this export is what tells you what it undid:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | sudo -u vcon tee /backup/vcon-server/before-restore.jsonl >/dev/null
```

Move the current data directory aside and copy the backup into its place.
`cp -a`, run as root, keeps the files' owner and modes:

```sh
sudo mv /var/lib/vcon-server /var/lib/vcon-server.old
sudo cp -a "$BACKUP" /var/lib/vcon-server
```

With the objects in an S3 bucket, the backup holds them as files in the
data directory, and holds no claim on the bucket (see
[objects in an S3 bucket](#objects-in-an-s3-bucket)). Take the `[storage]`
table and the tables under it out of the configuration, so the restored
server reads its objects from the data directory. On
[keep vCons in an S3 bucket](@/docs/s3-storage.md#add-the-storage-table)
they are the last tables of the file, so this removes them and every line
after them. It keeps the configuration as it was in `$CONFIG.s3`, to
[move the objects to a bucket again](#move-the-objects-to-a-bucket-again)
later:

<!-- docs-test: only s3 -->
```sh
sudo cp -p $CONFIG $CONFIG.s3
sudo sed -i '/^\[storage/,$d' $CONFIG
sudo grep -q '^\[storage' $CONFIG || echo "no storage table"
```

```text
no storage table
```

Check the restored data directory before starting:

```sh
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

`check` opens every stored version. It exits 1 when it finds a problem, and
its report says which. Under any master key other than the backup's, it
refuses with
`vcon-server: the master key is not the one server.sqlite was made under`.

## Find what the restore undid

`audit erasures-missing` reads the export and the restored data directory,
with the server stopped. It finds the newest record the restored log still
holds, and reports each record after it that the restore undid: a party
erased, a vCon deleted or expired, a key revoked, and an `export` run, whose
files are outside the server. It exits 1 while anything is still undone:

```sh
sudo -u vcon vcon-server audit erasures-missing --tenant "$TENANT" \
  --log /backup/vcon-server/before-restore.jsonl --config $CONFIG > undone.jsonl || echo "exit $?"
jq -c 'select(.action != null) | {action, missing}' undone.jsonl
```

```text
vcon-server: 2 thing(s) the restore undid are still undone; see the report
exit 1
{"action":"delete","missing":true}
{"action":"key_revoke","missing":true}
```

Each line names the record (`record`, its `seq` in the export, and `at`)
and what the restored data holds now: the vCon is `live` again, and the key
is `active` again. The last line counts them. `--since` with an RFC 3339
time takes the records after that time instead, for a log that shares no
record with the restored one.

The report changes nothing. With `--apply` the command runs each missing
[erasure](@/docs/per-party-erasure.md#backups-exports-and-replicas) again,
as the next section says. The keys and the vCons are for you to revoke and
delete again once the server runs, as this page does below.

Start the server, under systemd:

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

## What the restore brings back

The data directory is as it was when the backup was taken. The vCon deleted
after the backup is back, byte for byte, and **the key revoked after the
backup is valid again**:

```sh
curl -sS -o restored.vcon -w '%{http_code}\n' "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY"
cmp restored.vcon backup.vcon && echo "the same bytes"
```

```text
200
the same bytes
```

Revoke such a key again at once. The report of
[the step above](#find-what-the-restore-undid) names each one by its id, in
`key`, with `key_state` `active`. Here it is the key this page revoked:

```sh
jq -r 'select(.action == "key_revoke" and .missing) | .key' undone.jsonl
sudo -u vcon vcon-server key revoke "$KEY_ID" --config $CONFIG
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY"
```

```text
<key id>
401
```

Delete again each vCon the report lists as `live`, with a key that has the
`delete` [scope](@/docs/glossary.md#scope). Also gone after a restore: the vCons, tenants and keys made
after the backup, with their audit records. Versions in the backup that are
due for purge are purged again by the sweep at start.

Once the restored server is checked, remove the old data directory:

```sh
sudo rm -rf /var/lib/vcon-server.old
```

## Erasures a restore undid

An [erasure of one party's data](@/docs/per-party-erasure.md#backups-exports-and-replicas)
is undone in the same way: a backup made before it still holds the erased
versions and their keys, so a restore from it brings the data back. The
report lists each `erase_party` record after the backup, with the vCon
(`live`, `deleted` or `absent`), the party at the record's index (`present`,
`erased`, `not_found`, or `sealed` for a signed or [encrypted vCon](@/docs/glossary.md#encrypted-vcon)), and
whether the record's `fingerprint` `matches` that party. Run it with the
server stopped and `--apply`, and it erases each missing party again, as
`POST /vcons/{uuid}/erase-party` would, recorded as `erase_party` with the
actor `restore`:

<!-- docs-test: skip the server runs again at this point of the page, and --apply needs it stopped (commands/restore_tests.rs covers the apply) -->
```sh
sudo -u vcon vcon-server audit erasures-missing --tenant "$TENANT" \
  --log /backup/vcon-server/before-restore.jsonl --apply --config $CONFIG
```

- **The party must be the one erased.** A record states a keyed `fingerprint`
  of the party that was erased. If the vCon was replaced after the backup, the
  party at that index can be another one. Its fingerprint then differs, and it
  is not erased. A record of a very old release has no fingerprint, and after a
  rotation of the tenant key a fingerprint cannot be compared. Such a record is
  run again only with `--trust-index`, after you have read the restored vCon and
  found the person meant at that index.
- **A new subject or new times stay.** An erasure can take the subject and the
  exact times with the party. A vCon that was written again after it, before
  the backup, has new ones, which `--since` does not bring into question:
  since 0.7.4 they are not reported as missing. When a client wrote the vCon
  again after the restore, no log says whether they are the old ones. They are
  reported, and taken only with `--trust-index`, after you have read them.
- **The export must be the log, whole.** The command checks the export's
  hash chain before it reads a record: each record's `leaf`, each place
  from the first, and, up to the newest record the restored log still
  holds, the restored log's own records. An export changed, with a record
  taken out, cut at its start, or of another tenant is refused with
  `its hash chain breaks at place <n>`, and nothing is run. An export cut
  at its end cannot be told from a log that ended there: export the log
  just before the restore.
- **The erasure's refusals stay.** A [legal hold](@/docs/glossary.md#legal-hold), a signed or encrypted
  vCon, an `amended_from` member (`amended` in a vCon of 0.4.0), and a part
  shared with another party are refused as the route refuses them, and
  recorded. The record does not say
  whether the erasure allowed shared parts, so `--erase-shared` says it.
  A refusal of the fingerprint check is recorded the same way: an
  `erase_party` record of the actor `restore` with status 409.
- **What else the erasure asked for is repeated.** Since 0.7.3 a line says in
  `subject` and `coarse_times` whether the erasure also took the vCon's
  subject and its exact times, which the log has records of. `--apply` asks
  for them again.
- **A party whose fingerprint differs stays in the report.** The command
  cannot tell whether the person erased is in the restored vCon under
  other details, so it counts the record as undone on every run. Read the
  party at that index: if it is the person meant, erase it with
  `POST /vcons/{uuid}/erase-party`, and the next run finds it erased. If it
  is not, nothing of that person is left to erase there; run again with
  `--since` a time after that record, which leaves out every record before
  that time, so take it from the line of the record and check the lines
  before it first.
- **Then complete the purge again.** Rotate the keys and destroy the old
  backups as [per-party erasure](@/docs/per-party-erasure.md#backups-exports-and-replicas)
  says. [Erase one party's data](@/docs/erase-party.md#run-the-erasure-again-after-a-restore)
  shows a run.

## Copy it with the server stopped

`backup` is the way to copy a running server's data. With the server
stopped, the data directory can also be copied with `tar`. The copy holds
the data directory's two lock files, `lock` and `lock.commands`, as a
command that runs alone does, so no server or other command can start while
it runs. The [upgrade](@/docs/upgrading.md#copy-the-data-directory) page uses this copy too.

<!-- docs-test: skip the upgrade page runs this copy, with the server stopped as its steps leave it -->
```sh
sudo install -d -m 0700 /backup/stopped
sudo systemctl stop vcon-server
sudo flock --nonblock /var/lib/vcon-server/lock flock --nonblock /var/lib/vcon-server/lock.commands \
  tar -C /var/lib -cf /backup/stopped/vcon-server-data-$(date -u +%Y%m%dT%H%M%SZ).tar vcon-server
sudo systemctl start vcon-server
```

The archive goes in a directory of its own, for root alone; `/backup`
itself stays open to the service account, which writes `backup`'s copies
under it. If a server or a command still holds the data directory, `flock`
exits 1 and nothing is copied. Store the archive away from the master
key's copies.

Restore it with the server stopped, and check it before starting. `tar -p`,
run as root, keeps the files' owner and modes:

<!-- docs-test: skip the upgrade page runs this restore, with the server stopped as its steps leave it -->
```sh
sudo systemctl stop vcon-server
sudo mv /var/lib/vcon-server /var/lib/vcon-server.old
sudo tar -C /var/lib -xpf /backup/stopped/vcon-server-data-<time>.tar
sudo -u vcon vcon-server check --config /etc/vcon-server/vcon-server.toml
sudo systemctl start vcon-server
```

Do not copy a running server's files with `tar` or `cp`: each file is read
at a different moment, and a catalog copied in the middle of a transaction
may be corrupt. [Operations](@/docs/operations.md#or-take-a-filesystem-snapshot)
describes a filesystem snapshot, the other way to copy while the server
runs.

## When a step fails

- **A `curl` error, or `401`, `403` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`the backup's path already exists; a backup is written to a new directory`:**
  the directory `backup` was told to make is there already. Name one that
  does not exist.
- **`the backup could not be written, or the data could not be read`:**
  the service account cannot write the directory that is to hold the
  backup, or cannot read the data directory. Name a directory inside one
  that `vcon` can write, and run the command as `vcon`.
- **`the backup was made but does not open, so it was removed: <file>: <cause>`:**
  the copy was opened to check it, and `<file>` did not open. Nothing is
  left of it. With the root key in OpenBao or Vault, a service that stopped
  answering is one cause: run `backup` again once it answers. For any other
  cause, run `check` with the server stopped.
- **`the registry cannot be opened: registry.key is missing: ...`, on a
  restored copy:** a backup made with release 0.6.2, 0.6.3 or 0.6.4 lacks the
  file. [Repair the backup](@/docs/openbao-transit.md#repair-a-backup-made-by-0-6-2-to-0-6-4).
- **`the master key is not the one server.sqlite was made under`, from
  `check` on the restored directory:** the configuration names a master key
  other than the one that was current when the backup was taken. Point
  `master_key` at that key's copy, found by its id in
  [back up the master key](#back-up-the-master-key).
- **The restored server does not start, with `Permission denied (os error 13)`:**
  the restored files are not owned by `vcon`. Give them back with
  `sudo chown -R vcon:vcon /var/lib/vcon-server`, as in
  [getting started](@/docs/getting-started.md#allow-it-to-lock-its-memory).
- **The restored server does not start, with `the audit anchor file <file> holds a server checkpoint newer than any the registry holds`:**
  the configuration sets `audit.anchor.file`, and that file holds server
  [checkpoints](@/docs/glossary.md#checkpoint) made after the backup was taken, so the start takes the
  restore for audit logs put back from an older copy (see
  [the hash tree and signed checkpoints](@/docs/audit-logs.md#the-hash-tree-and-signed-checkpoints)).
  Put back the newest copy of the data directory, as the message says,
  then start the server again.
- **A key revoked after the backup works again:** the restore brought it
  back. Revoke it again, as in
  [what the restore brings back](#what-the-restore-brings-back).

## Objects in an S3 bucket

This section applies to a server whose objects are in an S3 bucket (see
[keep vCons in an S3 bucket](@/docs/s3-storage.md)), packed in Parquet files
or not.

- **`backup` copies the objects out of the bucket.** It writes the same
  layout as for local objects: each object a copied catalog names is read
  from the bucket and written as a file below the backup's `objects/`
  directories, one request for each version. The bucket must be reachable
  from the host where `backup` runs, and its key must be able to get
  objects; any other error from the bucket stops `backup` with exit 1. A
  version whose object is missing from the bucket makes `backup` copy that
  tenant again, as a purge during the copy does.
- **A packed version is copied as an object file.** With
  [Parquet storage](@/docs/parquet-storage.md), `backup` reads each packed
  version's row from its Parquet file and writes it as a file below
  `objects/`. The backup's catalogs name no Parquet file.
- **The backup holds no `storage.claim`.** A server started from a restored
  backup with the same `[storage]` table refuses the prefix, with
  [the prefix holds objects but no claim](@/docs/s3-storage.md#the-prefix-holds-objects-but-no-claim)
  or [another server holds the prefix](@/docs/s3-storage.md#another-server-holds-the-prefix).
  This is on purpose: its start-up recovery would remove every object of a
  version stored after the backup.
- **Restore it with the objects in the data directory.** Restore the backup
  as above, and take the `[storage]` table out of the configuration, as
  [restore the data directory](#restore-the-data-directory) does: the
  restored server reads its objects from the files the backup wrote. To
  keep them in a bucket again, move them with
  [`storage move-objects`](@/docs/s3-storage.md#move-objects-stored-in-the-data-directory)
  to an empty bucket or prefix.
- **A copy of the bucket made by the storage service** (replication, a
  snapshot, versioning) is not a vcon-server backup: it has no catalog, so
  nothing in it opens without one. It also keeps the bytes of every version
  purged after the copy, so destroy it on the same schedule as old catalog
  backups, as [what a key rotation does to backups](@/docs/operations.md#what-a-key-rotation-does-to-backups)
  explains.

[Operations](@/docs/operations.md#objects-in-an-s3-bucket) describes what
else the server does with the bucket.

### Move the objects to a bucket again

The restored server keeps its objects as files until they are moved. The
prefix the backed-up server used still holds that server's claim, so the
restored data directory is refused there with
[another server holds the prefix](@/docs/s3-storage.md#another-server-holds-the-prefix).
Give the `[storage.s3]` table a prefix of its own, here `restored/`, and
move the objects to it with the server stopped. `storage move-objects`
claims the new prefix, and no object file is left in the data directory:

<!-- docs-test: only s3 -->
```sh
sudo systemctl stop vcon-server
sudo sed '/^\[storage\.s3\]/a prefix = "restored/"' $CONFIG.s3 \
  | sudo install -m 0400 -o vcon -g vcon /dev/stdin $CONFIG
sudo -u vcon vcon-server storage move-objects --config $CONFIG \
  | jq -c 'select(.tenant != null) | {missing}'
sudo find /var/lib/vcon-server/tenants -path '*/objects/*' -type f | wc -l
```

```text
{"missing":0}
0
```

Start the server and read the vCon back from the bucket, with a read key
of its own, since the page revoked `$KEY` above:

<!-- docs-test: only s3 -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
READER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read \
  --label backup-reader --config $CONFIG | jq -r .token)
curl -sS -o moved.vcon -w '%{http_code}\n' "$URL/vcons/$UUID" -H "Authorization: Bearer $READER"
cmp moved.vcon backup.vcon && echo "the same bytes"
```

```text
answering
200
the same bytes
```

## Catalogs in PostgreSQL

With the [catalogs in PostgreSQL](@/docs/postgres-catalog.md), a preview,
`vcon-server backup` is refused and leaves nothing at the path it was
given: the registry and the catalogs are rows of the database, which
PostgreSQL's own tools copy. A backup is then three things kept together:
a `pg_dump` of the catalog database, or a base backup with WAL archiving;
a copy of the bucket; and the master key file. The page's
[back it up](@/docs/postgres-catalog.md#back-it-up) says what each holds
and what a key rotation does to an old dump.

## Clean up

Take the certificate back out of the shell:

```sh
unset CURL_CA_BUNDLE
```

To take the nightly job away again, see
[remove the service](@/docs/uninstall.md#remove-the-service) on the uninstall page.

## Next

- [Seal backups to a custodian](@/docs/sealed-backups.md): backups that the server itself cannot open.
- [Revoke and rotate keys](@/docs/rotate-keys.md): what a new master key does to old backups.
- [Operations](@/docs/operations.md): what else to look at once a week.
