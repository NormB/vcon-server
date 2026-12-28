+++
title = "Seal backups to a custodian"
description = "Make backups that a thief cannot open, not even with the server's own keys: a key that a second person keeps, how to check a backup without it, and how to rehearse the restore."
weight = 25

[extra]
group = "how-to"
+++

Somebody who takes over the server can read its [master key](@/docs/glossary.md#master-key), and with it every plain backup. A
**sealed** backup is closed with the public key of another person, the custodian. The matching private key is
never on the server, so neither the server nor the thief can open it.

**Do you need it?** Yes, if backups lie where others can reach them, or if one stolen machine must not open
years of old backups. If nobody but you can reach the backups, a [plain backup](@/docs/backup-and-restore.md) is
less work: no second person, and no second key that can be lost.

**Losing every private seal key loses every backup sealed to them.** No one
can recover it: not the server, not the master key, not the project. So
this page makes two keys, and has each custodian open a backup before the
first one is relied on.

The commands need release 0.7.0 or later. The bytes of a sealed backup are on
[the sealed backup format](@/docs/sealed-backup-format.md).

## Who holds what

| Key | Held by | Opens |
|---|---|---|
| Private seal key, one for each custodian | the custodian, on a machine that is not the server, with a copy elsewhere | the seal. What is inside is still encrypted under the master key |
| Master key, or the right to use the transit key | the operator | what is inside, once the seal is open |
| Signing key | the server | nothing. It shows which server made a backup |
| Public keys and receipts | anyone | nothing |

Give the seal key and the master key to different people. Then no one
person, and no one theft, opens a backup. Two custodians protect against a
lost key, not against a dishonest custodian: each can open the seal alone.

## Before you start

- A running server, set up as in [getting started](@/docs/getting-started.md).
- For each custodian, a machine that is not the server, with the same
  `vcon-server` program. It needs no configuration and no network.
  On this page, `/srv/custodian-a` and `/srv/custodian-b` stand for those
  machines.
- Room on the disk of the data directory for a copy of every [tenant](@/docs/glossary.md#tenant)'s
  [catalog](@/docs/glossary.md#catalog) and `server.sqlite`, and of the largest catalog twice. They stay in
  `backup-scratch` there until the backup ends, and `backup` stops before the
  first copy when the room is not there.
- Backup storage. `/backup/sealed` stands for it here. A store that the
  server can add to and cannot overwrite also stops a server that was taken
  over from deleting old backups.

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
sudo install -d -m 0700 -o "$(id -un)" /srv/custodian-a /srv/custodian-b
sudo install -d -m 0700 -o vcon -g vcon /backup /backup/sealed
```

## Make a key for each custodian

Each custodian runs this on their own machine. At a terminal,
`keygen` makes a passphrase of 24 characters and shows it once: write it
down, and keep it apart from the file.

<!-- docs-test: skip it asks for a terminal, and the next block runs the same command with a passphrase file -->
```sh
vcon-server backup keygen --out /srv/custodian-a/seal.key
```

Without a terminal, name a file that holds the passphrase, on one line:

```sh
for who in a b; do
  (umask 077; head -c 15 /dev/urandom | base32 > /srv/custodian-$who/passphrase)
  vcon-server backup keygen --out /srv/custodian-$who/seal.key \
    --passphrase-file /srv/custodian-$who/passphrase
done
```

```text
{"id":"<id a>","kind":"seal","private":"/srv/custodian-a/seal.key","public":"/srv/custodian-a/seal.key.pub"}
{"id":"<id b>","kind":"seal","private":"/srv/custodian-b/seal.key","public":"/srv/custodian-b/seal.key.pub"}
```

Send `seal.key.pub` to the operator. Read the `id` to them over another
channel, such as the telephone: it shows that the file was not replaced on
the way. Keep a second copy of `seal.key`, with its passphrase, in another
place.

## Make the server's signing key

The signature shows which server made a backup, and that nothing was
changed since. Keep the key outside the data directory, in a directory the
service account can write: the server keeps its journal of backups there.

```sh
sudo install -d -m 0700 -o vcon -g vcon /var/lib/vcon-server-backup
sudo -u vcon vcon-server backup keygen --signing --out /var/lib/vcon-server-backup/signing.key
```

```text
{"id":"<signer id>","kind":"signing","private":"/var/lib/vcon-server-backup/signing.key","public":"/var/lib/vcon-server-backup/signing.key.pub"}
```

Give `signing.key.pub` to each custodian, and to whoever checks the backups:

```sh
for who in a b; do
  sudo install -m 0644 -o "$(id -un)" /var/lib/vcon-server-backup/signing.key.pub /srv/custodian-$who/server.pub
done
```

## Configure the server

Put the custodians' public keys on the server, and name each with its id:

```sh
for who in a b; do
  sudo install -m 0644 /srv/custodian-$who/seal.key.pub /etc/vcon-server/custodian-$who.pub
done
ID_A=$(jq -r .id /srv/custodian-a/seal.key.pub)
ID_B=$(jq -r .id /srv/custodian-b/seal.key.pub)
sudo tee -a $CONFIG >/dev/null <<END

[backup]
recipients = [
  { file = "/etc/vcon-server/custodian-a.pub", id = "$ID_A" },
  { file = "/etc/vcon-server/custodian-b.pub", id = "$ID_B" },
]
signing_key = "/var/lib/vcon-server-backup/signing.key"
require_sealed = true
END
```

The id pins the key: a file that holds another one is refused. With
`require_sealed`, a backup that would not be sealed is refused too. `backup`
reads the configuration on each run, so the server need not restart.

If you have the [nightly job](@/docs/backup-and-restore.md#back-up-every-night) of the plain backup, change its
script now: to the `backup` command of the next section, and to `backup verify` in place of `check`.

## Make a sealed backup

Name a directory, and the backup gets a name with its time and number:

```sh
sudo -u vcon vcon-server backup /backup/sealed --config $CONFIG \
  | sudo -u vcon tee /backup/last.json | jq -c '{made, number, history}'
SEALED=$(sudo jq -r .to /backup/last.json)
```

```text
{"made":true,"number":1,"history":"first"}
```

The output also holds the `receipt`: the statement the server signed about
this backup. Send it to the custodians in the same job, by your own means,
such as mail or a log server. **Keep receipts away from the server and from
the backups.** The newest one is the only thing that shows that an older
backup was put in place of a newer one.

```sh
sudo jq -c .receipt /backup/last.json > /srv/custodian-a/newest.receipt
```

`made` says that the backup was made, not that it arrived: after a copy to
other storage, check the copy there, as the next step does.

To write to a tape or an object store, use `-` for the target. The report
then goes to standard error:

<!-- docs-test: skip the storage command is yours -->
```sh
sudo -u vcon vcon-server backup - --config $CONFIG 2>last.json | aws s3 cp - s3://<bucket>/vcon.sealed
```

## Check a backup without a private key

Anyone with the server's public key can run this on any
machine, after each backup and before an old one is deleted:

```sh
sudo cat "$SEALED" | vcon-server backup verify - --signer /srv/custodian-a/server.pub \
  --newest /srv/custodian-a/newest.receipt --recipient "$ID_A" --recipient "$ID_B" | jq .checks
```

```text
{
  "not_older_than_the_receipt": "proven",
  "opens_under_the_root_key": "not checked",
  "opens_with_a_private_key": "not checked",
  "sealed_to_the_recipients_given": "proven",
  "signed_by_the_signer": "proven",
  "whole_and_unchanged": "proven"
}
```

The two `not checked` are what it cannot show. `needs_root`, in the same report,
names the master key or the transit key that the backup needs. Keep that
key for as long as the backup. For a backup of `backup seal` it is null:
the server does not know what is in the files.

A missing byte is found, and so is a changed one:

<!-- docs-test: exit 1 -->
```sh
sudo cat "$SEALED" | head -c -1 | vcon-server backup verify - --signer /srv/custodian-a/server.pub
```

```text
vcon-server: the backup is cut short: it ends in its closing part
```

## Rehearse a restore

Do this before the first backup is relied on, then every three months, and
after any change of a key. It takes two people, so that no machine ever has
both keys.

**1. Each custodian** opens a copy of the backup on their own machine.
Nothing is written:

```sh
sudo install -m 0600 -o "$(id -un)" "$SEALED" /srv/custodian-a/backup.sealed
sudo install -m 0600 -o "$(id -un)" "$SEALED" /srv/custodian-b/backup.sealed
for who in a b; do
  vcon-server restore /srv/custodian-$who/backup.sealed --rehearse --key /srv/custodian-$who/seal.key \
    --passphrase-file /srv/custodian-$who/passphrase --signer /srv/custodian-$who/server.pub \
    | jq -c '.checks | {opens_with_a_private_key, every_file_as_it_was_read}'
done
```

```text
{"opens_with_a_private_key":"proven","every_file_as_it_was_read":"proven"}
{"opens_with_a_private_key":"proven","every_file_as_it_was_read":"proven"}
```

**2. One custodian** restores it to a new directory. It needs no
configuration and no master key, and what it writes is still encrypted
under the master key:

```sh
vcon-server restore /srv/custodian-a/backup.sealed /srv/custodian-a/restored --key /srv/custodian-a/seal.key \
  --passphrase-file /srv/custodian-a/passphrase --signer /srv/custodian-a/server.pub \
  --newest /srv/custodian-a/newest.receipt | jq -c '.contents | {kind, dropped}'
```

```text
{"kind":"data-directory","dropped":<dropped>}
```

**3. The operator** takes that directory to a host used for nothing else,
with the master key and without the seal key, and checks it:

```sh
sudo cp -r /srv/custodian-a/restored /srv/rehearsal
sudo chown -R vcon:vcon /srv/rehearsal
sudo -u vcon vcon-server check --restored /srv/rehearsal --config $CONFIG \
  | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

`--restored` takes only the [root key](@/docs/glossary.md#root-key) from the configuration. Everything else
comes from the directory: a live bucket or database cannot stand in for the
backup.

**4. Remove** both copies. Do not leave an opened backup on a server: one
that is taken over could then read it.

```sh
sudo rm -rf /srv/rehearsal /srv/custodian-a/restored
```

## Restore after a disaster

Steps 2 and 3 above are the restore. Then put the directory in the data
directory's place, as
[restore the data directory](@/docs/backup-and-restore.md#restore-the-data-directory)
does, and [find what the restore undid](@/docs/backup-and-restore.md#find-what-the-restore-undid).
Keep `/var/lib/vcon-server-backup` as it is: with its journal, the next
backup goes on with the numbers, and says `"history":"log-behind"`.

## Move over from plain backups

What this page promises holds only for backups that exist sealed and
nowhere else. Once a sealed backup is made and rehearsed, seal the old
plain ones or destroy them:

```sh
sudo -u vcon mkdir -p /backup/old-plain && echo example | sudo -u vcon tee /backup/old-plain/file >/dev/null
sudo -u vcon vcon-server backup seal /backup/sealed /backup/old-plain --config $CONFIG | jq -c .contents
sudo rm -rf /backup/old-plain
```

```text
{"bytes":8,"dropped":0,"files":1}
```

`backup seal` does not look into the files. An old plain backup still needs
the root key it was made under: write down which one, and keep it. For a
[catalog in PostgreSQL](@/docs/postgres-catalog.md), give it the program
that dumps the database: it seals the dump only if the program ends without
a failure.

<!-- docs-test: skip it needs the PostgreSQL catalog -->
```sh
sudo -u vcon vcon-server backup seal /backup/sealed --name dump.sql --config $CONFIG -- pg_dump vcon
```

## Keys over time

| Event | Do |
|---|---|
| A custodian's private key is lost | Make a new key, change `recipients`, make a backup at once. Old backups open with the other custodian's key |
| A private seal key is stolen | The same. Old backups stay as they are: the thief also needs the master key. Destroy those you can, and rotate the master key |
| The master key is rotated | `rekey master` lists the backups that need the old one, and those of `backup seal`, which may, and stops. Keep the old master key until the last of them is gone, or give them up with `--acknowledge-backups` |
| The signing key is rotated | Run `keygen --signing` with a new name in the same directory, change `signing_key`, and hand the new public file over. Verify with both: `--signer` may repeat |
| The signing key is stolen | Trust only backups that match a receipt you already had |
| Backups are to become unreadable | Destroy every copy of every private key they are sealed to. That ends **all** backups of those keys, so use a key for each retention period. Check for [legal holds](@/docs/retention-and-holds.md) first |

A sealed backup made before an [erasure](@/docs/per-party-erasure.md#backups-exports-and-replicas)
still holds the erased data, for a custodian and an operator together,
until the backup or its seal keys are destroyed. Sealing limits who can
read it. It erases nothing.

## When a step fails

- **`one recipient: if its private key is lost, this backup is lost`:** add
  a second custodian. `--single-recipient` accepts the risk.
- **`holds the key <id>, not the one backup.recipients names for it`:** the
  public key file on the server is not the custodian's. Find out who
  replaced it before you change the id.
- **`the copies of the catalogs need <n> bytes, and <m> are free there`:**
  make room on the disk of the data directory. Nothing was copied.
- **`the backup is made, but its receipt cannot be written`:** take the
  receipt from the report. The backup is good.
- **`is another user's directory`, from `restore`:** someone else made
  `<dir>.partial`. Restore into a directory that only you can write.
- **`the backup is not sealed to this private key`:** another custodian's
  key opens it. `backup verify` lists the ids.
- **`the backup is older than the receipt`:** a newer backup was made. Look
  for it, and ask why this one is in its place.
- **`the backup and the receipt are on two branches of one series`:** two
  servers with the same signing key both make backups, such as a server and
  its clone. Decide which is right.
- **`the backup is signed by the key <id>, which is not one of the signers
  given`:** give the right server's public key. If it is lost,
  `restore --unknown-signer` opens the backup and says that its origin is
  not proven. Anyone with the public seal key can have made such a file.
- **`chunk <n> of the backup was changed`:** look for another copy of the
  backup. If there is none, `restore --salvage` writes the files that are
  undamaged and lists the rest. It cannot prove that the server made them.
- **`something follows the end of the backup`:** some tape tools fill the
  last block with zeros. Read the backup back with its real length.

## Next

- [Back up and restore](@/docs/backup-and-restore.md): the plain backup, and the restore.
- [Security](@/docs/security.md#sealed-backups): what each threat gets.
- [Command line](@/docs/command-line.md#sealed-backups): every flag.
