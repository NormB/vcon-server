+++
title = "Uninstall vcon-server"
description = "Take vcon-server off a host: stop it, remove the program, its service and its account, and then decide what becomes of the data, the master key and the backups."
weight = 28

[extra]
group = "how-to"
+++

This page undoes [install](@/docs/install.md) and
[getting started](@/docs/getting-started.md), in two halves:

1. **The program and the service** go first. Nothing in them holds a [vCon](@/docs/glossary.md#vcon), and you can
   install them again.
2. **The data, the [master key](@/docs/glossary.md#master-key), the configuration and the backups stay** until you remove them
   yourself, in the [last section](#what-stays-until-you-remove-it). Once the master key and every copy of it are gone, no one
   can read the data or any backup again.

## Before you start

- **How it was installed.** Every path on the install page puts the binary
  at `/usr/local/bin/vcon-server`. Install with cargo also leaves a copy in
  `~/.cargo/bin`, and build from source leaves the clone. For a server in a
  container, follow [remove everything](@/docs/container.md#remove-everything)
  on the container page instead: it removes the container, the image and
  the volumes, the data and the master key with them.
- **Whether the vCons must be kept.** [Retention periods](@/docs/glossary.md#retention-period) and [legal holds](@/docs/glossary.md#legal-hold)
  live in the data directory, and so do the [audit logs](@/docs/glossary.md#audit-log). If anyone may still
  need them, take a backup first, as in
  [back up and restore](@/docs/backup-and-restore.md), with a copy of the
  master key kept apart from it, and keep both.
- **`sudo`**, and the shell you installed with for the cargo and source
  paths: their steps run as the user who built.

## Stop the server

Under systemd, stop it and keep it from starting at boot. `systemctl`
names the link it removes, then reports the unit inactive:

<!-- docs-test: only systemd -->
```sh
sudo systemctl disable --now vcon-server
systemctl is-active vcon-server || true
```

```text
Removed '/etc/systemd/system/multi-user.target.wants/vcon-server.service'.
inactive
```

Without systemd, stop it with `vcon-server stop`. It sends
SIGTERM to the server that holds this configuration's data directory and
to no other process, so a `vcon-server` in a container on the same host
keeps running. It waits until the server has exited, then prints
`{"pid":<pid>,"stopped":true}`, or `{"stopped":false}` when none runs.

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

## Remove the program

Installed from a release archive, remove what the download left in the
directory you downloaded in: the archive, its directory, the checksums and
their signature:

<!-- docs-test: only release -->
```sh
rm -rf "$ARCHIVE" "${ARCHIVE%.tar.gz}" SHA256SUMS.txt SHA256SUMS.txt.sigstore.json
```

`$ARCHIVE` is the archive's name, as the install page set it.

Installed with cargo, remove cargo's copy:

<!-- docs-test: only cargo -->
```sh
cargo uninstall vcon-server
```

Built from source, remove the clone and its `target` directory, several
gigabytes. From inside the clone:

<!-- docs-test: only source -->
```sh
cd "$(git rev-parse --show-toplevel)/.."
rm -rf vcon-server
```

Then, on every path, remove the binary, and the old one the
[upgrade page](@/docs/upgrading.md) keeps as `vcon-server.previous`:

```sh
sudo rm -f /usr/local/bin/vcon-server /usr/local/bin/vcon-server.previous
hash -r
command -v vcon-server || echo "vcon-server is not installed"
```

```text
vcon-server is not installed
```

If you installed Rust with rustup only to build vcon-server, remove it too.
This removes `~/.cargo` and `~/.rustup`, with every tool cargo installed:

<!-- docs-test: only cargo -->
```sh
rustup self uninstall -y
```

<!-- docs-test: only source -->
```sh
rustup self uninstall -y
```

## Remove the service

The systemd unit:

<!-- docs-test: only systemd -->
```sh
sudo rm /etc/systemd/system/vcon-server.service
sudo systemctl daemon-reload
```

The timer for the nightly backup, if you
[made one](@/docs/backup-and-restore.md#back-up-every-night):

<!-- docs-test: only systemd -->
```sh
if systemctl cat vcon-server-backup.timer >/dev/null 2>&1; then
  sudo systemctl disable --now vcon-server-backup.timer 2>/dev/null
fi
sudo rm -f /etc/systemd/system/vcon-server-backup.service \
  /etc/systemd/system/vcon-server-backup.timer /usr/local/sbin/vcon-server-backup
sudo systemctl daemon-reload
```

The [memory-lock](@/docs/glossary.md#memory-lock) limit, the copy of the certificate for clients, and the
service account with its group:

<!-- docs-test: only service -->
```sh
sudo rm -f /etc/security/limits.d/vcon-server.conf
sudo rm -rf /usr/local/share/vcon-server
sudo userdel vcon
getent passwd vcon || echo "no user vcon"
```

```text
no user vcon
```

The data directory and `/etc/vcon-server` are still there, owned by the
number the account had. If you keep them and make the account again later,
its number may differ: give them to it with
`sudo chown -R vcon:vcon /var/lib/vcon-server /etc/vcon-server`.

Remove the lines the pages added to `/etc/hosts`, such as
`127.0.0.1 vcon.example.com`, with `sudoedit /etc/hosts`.

## What stays until you remove it

| What | Where | Holds |
|---|---|---|
| The configuration and the secret files | `/etc/vcon-server` | `vcon-server.toml`, the master key, the certificate and its key, and any other key file the pages made |
| The data directory | `/var/lib/vcon-server` | the catalogs, the sealed vCons, the audit logs, retention periods and legal holds |
| Copies beside it | `/var/lib/vcon-server.*` | copies the upgrade, restore and erasure pages make: `vcon-server.upgraded`, `vcon-server.old` and `vcon-server.erased` |
| Backups | your backup storage (`/backup` on the pages) | copies of the data directory and exported audit logs |
| The signing key of [sealed backups](@/docs/sealed-backups.md) (since 0.7.0) | `/var/lib/vcon-server-backup` | the private key that signs them, its public half, and the journal of the backups made |
| The custodians' private seal keys (since 0.7.0) | with each custodian | what opens the sealed backups: no one else can |
| Copies of the master key | your key storage (`/srv/key-copies` on the pages) | the master key, one file per key id |
| The terminal UI's files | `~/.config/vcon-server` of each user who ran [the terminal UI](@/docs/tui.md) | its client file and a key's token |
| Objects in a bucket | the S3 bucket | the sealed vCons, when the objects are in a bucket: see [clean up](@/docs/s3-storage.md#clean-up) |
| Catalogs in PostgreSQL | the database | the catalogs, when they are in PostgreSQL: see [clean up](@/docs/postgres-catalog.md#clean-up) |

The data directory and the backups are encrypted: nothing in them can be
read without the master key, and none of them holds it. So the master key
decides what removing the rest means:

- **Keep the master key** (a copy in your key storage) and a backup, and
  the vCons can be restored on a new server, as in
  [restore the data directory](@/docs/backup-and-restore.md#restore-the-data-directory).
- **Remove the master key and every copy of it**, and the data directory
  and every backup made under it can never be read again, by anyone. A
  backup that you keep is then only bytes. Do this only when no vCon may
  be needed again, and no retention period or legal hold says otherwise.
- **A sealed backup needs both keys**: a [custodian](@/docs/glossary.md#custodian)'s private seal key and
  the master key. Keep both, or it is only bytes.

To remove the data, its copies and the configuration with the master key:

<!-- docs-test: only service -->
```sh
sudo rm -rf /var/lib/vcon-server /var/lib/vcon-server.* /var/lib/vcon-server-backup /etc/vcon-server
```

The backups and the copies of the master key, wherever you keep them. On
the pages' paths:

<!-- docs-test: only service -->
```sh
sudo rm -rf /backup/vcon-server /backup/stopped/vcon-server-* /backup/sealed /backup/last.json
sudo rm -f /srv/key-copies/vcon-server-master-*.key
```

The terminal UI's files, as each user who ran it:

<!-- docs-test: only service -->
```sh
rm -rf ~/.config/vcon-server
```

Nothing named `vcon-server` is left in the places the pages wrote:

<!-- docs-test: only service -->
```sh
sudo find /etc /var/lib /usr/local /backup /srv -name 'vcon-server*' 2>/dev/null | wc -l
```

```text
0
```

## When a step fails

- **`userdel: user vcon is currently used by process <pid>`:** the server,
  or a command run as `vcon`, still runs. `pgrep -a -u vcon` lists it; stop
  it as in [stop the server](#stop-the-server), then run `userdel` again.
- **`Failed to disable unit: Unit file vcon-server.service does not exist`:**
  the unit was never installed, or is already removed. Nothing runs under
  systemd; go on.
- **``error: package ID specification `vcon-server` did not match any packages``:**
  cargo did not install it. Go on with the binary in `/usr/local/bin`.
- **`rm: cannot remove '/var/lib/vcon-server': Device or resource busy`:**
  a filesystem is mounted there. Unmount it (`sudo umount /var/lib/vcon-server`),
  and remove its entry from `/etc/fstab`, then run `rm` again.
- **`find` prints a number other than 0:** run it without `| wc -l` to see
  what is left, and remove it if it is vcon-server's.
