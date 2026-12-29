+++
title = "Getting started"
description = "From the installed program to a running server that answers over HTTPS: an account, a master key, a certificate, a small configuration file, a first tenant with its keys, and the start at boot."
weight = 11

[extra]
group = "start"
recording_law = true
+++

vcon-server keeps [vCons](@/docs/what-a-vcon-is.md), files that each hold one conversation,
such as a call or a chat. It encrypts them, and gives them only to those who have a key. This
page takes you from the installed program to a running server. At the end you have:

- the service `vcon-server`, which runs under an account of its own and starts at boot;
- an encrypted store in `/var/lib/vcon-server`, with its key and settings in
  `/etc/vcon-server`;
- HTTPS on port 8443, with a certificate;
- one [tenant](@/docs/glossary.md#tenant), `acme`, and three keys to use it with.

Paste the commands in order. Stay in one shell and in one folder, because later steps use what
earlier steps set and saved. The commands themselves run in about a minute. If you paste a step
of the setup twice, it refuses and changes nothing. Only a key is made anew each time.

If you would rather run it with Docker, go to
[run it in a container](@/docs/container.md) instead.

## Before you start

- **The program.** `vcon-server --version` prints its version. If it does not,
  [install](@/docs/install.md) it first.
- **A few tools.** Install them as root: `sudo -i` opens a root shell, and `exit` leaves it. On
  Debian or Ubuntu:

  <!-- docs-test: only apt -->
  ```sh
  apt-get update -qq
  apt-get install -y -qq sudo curl openssl jq ca-certificates >/dev/null
  ```

  On Fedora:

  <!-- docs-test: only dnf -->
  ```sh
  dnf install -y -q sudo curl openssl jq diffutils
  ```

- **A name for the server.** Clients reach it by a DNS name, and its certificate holds that
  name. This page uses `vcon.example.com`. Write your own name wherever it appears.

## Make the service account and its directories

The server runs under its own account, `vcon`. Only that account can open the two
directories:

```sh
sudo useradd --system --user-group --no-create-home --home-dir /var/lib/vcon-server --shell /usr/sbin/nologin vcon
sudo install -d -m 0700 -o vcon -g vcon /var/lib/vcon-server
sudo install -d -m 0700 -o vcon -g vcon /etc/vcon-server
```

**From here on, run every `vcon-server` command with `sudo -u vcon`, never as root.** A
command that root runs leaves files that the server cannot open. The repair is in
[when it does not start](#when-it-does-not-start).

## Allow it to lock its memory

The server keeps its keys and your conversations out of the swap space. For that it locks
its memory, and it refuses to start where it may not. Allow it for the account `vcon`:

```sh
echo 'vcon - memlock unlimited' | sudo tee /etc/security/limits.d/vcon-server.conf
```

```text
vcon - memlock unlimited
```

Check it:

```sh
sudo -u vcon bash -c 'ulimit -l'
```

```text
unlimited
```

In a container this file is not enough: start the container with `--ulimit memlock=-1`, as
[run it in a container](@/docs/container.md) shows.

## Make the master key

The [master key](@/docs/glossary.md#master-key) is a file of 32 random bytes. It protects
all other keys, so whoever has it and the data can read everything:

```sh
head -c 32 /dev/urandom | sudo -u vcon tee /etc/vcon-server/master.key >/dev/null
sudo chmod 0400 /etc/vcon-server/master.key
sudo stat -c '%a %U %s' /etc/vcon-server/master.key
```

```text
400 vcon 32
```

**Make a copy now, and keep it somewhere else than the backups of the data.** Without this
file nobody can read the data again, and nobody can replace it. To tell copies apart,
label each with the key's id:

```sh
sudo sha256sum /etc/vcon-server/master.key | cut -c1-16
```

```text
<master key id>
```

## Get a certificate

The server speaks HTTPS only. It needs a certificate, `cert.pem`, and its private key,
`key.pem`. To begin, let the server make them:

```sh
sudo -u vcon vcon-server cert create --name vcon.example.com --dir /etc/vcon-server
```

```text
{"algorithms":["ECDSA P-256","ML-DSA-65"],"ca":"/etc/vcon-server/ca.pem","cert":"/etc/vcon-server/cert.pem","expires_at":"<expiry>","key":"/etc/vcon-server/key.pem","names":["vcon.example.com"]}
```

They are good for 90 days, and nobody outside trusts them yet. That is what the third file,
`ca.pem`, is for: a client that gets it trusts your server. Put a copy where every account
on this machine can read it, and look at what the certificate says:

```sh
sudo install -d -m 0755 /usr/local/share/vcon-server
sudo install -m 0644 /etc/vcon-server/ca.pem /usr/local/share/vcon-server/ca.pem
sudo openssl x509 -in /etc/vcon-server/cert.pem -noout -subject -nameopt RFC2253 -ext subjectAltName,basicConstraints
```

```text
subject=CN=vcon.example.com
X509v3 Subject Alternative Name:
    DNS:vcon.example.com
X509v3 Basic Constraints: critical
    CA:FALSE
```

**For a server that others use,** get a certificate that every client trusts already. Finish
this page first, then follow [get a Let's Encrypt certificate](@/docs/lets-encrypt.md). If
you have one from another authority, install its two files in place of those made above:

<!-- docs-test: skip the run makes a certificate above instead -->
```sh
sudo install -m 0400 -o vcon -g vcon fullchain.pem /etc/vcon-server/cert.pem
sudo install -m 0400 -o vcon -g vcon privkey.pem /etc/vcon-server/key.pem
```

The server reads these files when it starts, so restart it after each renewal.
[The command line](@/docs/command-line.md#certificates) shows how to make a certificate for
several names or for longer.

## Write the configuration

Save this as `vcon-server.toml` in the folder you are in:

<!-- docs-test: file vcon-server.toml -->
```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"
```

Then put it where the server reads it:

```sh
sudo install -m 0400 -o vcon -g vcon vcon-server.toml /etc/vcon-server/vcon-server.toml
```

These five settings are all that it must have. Everything else has a default: see
[configuration](@/docs/configuration.md).

At each start the server logs a reminder that recording conversations is regulated by law.
Read [recording and data-protection law](@/docs/recording-law.md), then turn the reminder
off with [`recording_law.acknowledged`](@/docs/configuration.md#recording-law). The setting
only says that you have read it; it does not make a recording lawful.

## Make the first tenant and its keys

A tenant is one customer or department, with vCons and keys of its own. Every vCon belongs
to one. Make the first before the server runs. If it runs already, stop it for this step with
`sudo systemctl stop vcon-server`:

```sh
sudo -u vcon vcon-server tenant create acme --config /etc/vcon-server/vcon-server.toml
```

```text
{"id":"<tenant id>"}
```

Keep the id in a variable:

```sh
TENANT=$(sudo -u vcon vcon-server tenant list --config /etc/vcon-server/vcon-server.toml | jq -r 'select(.name == "acme") | .id')
echo "$TENANT"
```

```text
<tenant id>
```

Every request to the server needs a key. Make three, each for one task:

| Variable | Who gets it | What it may do |
|---|---|---|
| `OPS` | You, the [operator](@/docs/glossary.md#operator-key) | Manage tenants and keys. It cannot read a vCon |
| `RECORDER` | The program that sends vCons | Store vCons of `acme`, and nothing else |
| `MONITOR` | Your monitoring | Ask whether the server is well |

```sh
OPS=$(sudo -u vcon vcon-server key create --operator --label ops --config /etc/vcon-server/vcon-server.toml | jq -r .token)
RECORDER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --label recorder-1 \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
MONITOR=$(sudo -u vcon vcon-server key create --operator --scope metrics --label monitor \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
sudo -u vcon vcon-server key list --config /etc/vcon-server/vcon-server.toml | jq -c '{label, scopes}'
```

```text
{"label":"ops","scopes":["admin"]}
{"label":"recorder-1","scopes":["write"]}
{"label":"monitor","scopes":["metrics"]}
```

**The server shows the text of a key once, when it makes the key, and never again.** So far
the three are only in your shell. `echo "$OPS"` prints one: put each into your password
store. `OPS` and `RECORDER` are for your real work. The next pages make keys of their own to
practice with.

**A key ends after 90 days.** Then the recorder can no longer store. See when each one ends:

```sh
sudo -u vcon vcon-server key list --config /etc/vcon-server/vcon-server.toml | jq -r '"\(.label) \(.expires_at)"'
```

```text
ops <expiry>
recorder-1 <expiry>
monitor <expiry>
```

From 31 days before, the server logs a warning once a day.
[Key expiry](@/docs/operations.md#key-expiry) shows how to replace a key in time, and how to
make one that lives shorter or longer.

## Start it with systemd

Save this as `/etc/systemd/system/vcon-server.service`. That needs root, for example
`sudoedit /etc/systemd/system/vcon-server.service`:

<!-- docs-test: only systemd; file /etc/systemd/system/vcon-server.service -->
```ini
[Unit]
Description=vcon-server
After=network-online.target

[Service]
Type=notify
TimeoutStartSec=infinity
User=vcon
Group=vcon
ExecStart=/usr/local/bin/vcon-server serve --config /etc/vcon-server/vcon-server.toml
LimitMEMLOCK=infinity
TimeoutStopSec=10min
Restart=on-failure
PrivateTmp=yes
NoNewPrivileges=yes
ProtectSystem=full

[Install]
WantedBy=multi-user.target
```

With `Type=notify`, `systemctl start` waits until the server takes requests, and fails when
it does not start. `TimeoutStartSec=infinity` gives it the time to look through all its
tenants first. Both lines are for 0.7.6 and later. An earlier release tells systemd nothing,
so leave them out with it, or the start waits for ever.

`LimitMEMLOCK` allows the service to lock its memory. `TimeoutStopSec` gives it time to
finish what it is erasing when you stop it. The last three lines of `[Service]` keep it
apart from the rest of the machine.

Start it, now and at each boot:

<!-- docs-test: only systemd -->
```sh
sudo systemctl daemon-reload
sudo systemctl enable --now vcon-server
```

The log is in the journal. Wait until the server is ready, then look:

<!-- docs-test: only systemd -->
```sh
timeout 30 sh -c 'until sudo journalctl -u vcon-server -o cat | grep -q "purge sweep"; do sleep 1; done'
sudo journalctl -u vcon-server -o cat | grep vcon_server::serve
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
<time>  INFO vcon_server::serve: purge sweep purged=0 <the other counts>
```

`serving` means that it takes requests. The purge sweep is the job that erases what is past
its time; there is nothing to erase yet. The log also has warnings about retention and the audit
anchor. They are normal at this point. If you started the server before, its older lines come
first.

**If `systemctl` says `Job for vcon-server.service failed`, or nothing is printed after 30
seconds, the server did not start.** systemd tries again and again until you stop it. See
[when it does not start](#when-it-does-not-start).

## Start it without systemd

Skip this if you use systemd. Open a second terminal, and run the server there:

<!-- docs-test: only no-systemd; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
<time>  INFO vcon_server::serve: purge sweep purged=0 <the other counts>
…
<time>  INFO vcon_server::serve: stopped
```

It keeps that terminal and logs there. Leave it running, and go on in the first terminal, which
has the keys. The last line comes when it stops. To keep it running after you log out, start
the same command from the init system or supervisor that you have.

## Check that it answers

Until DNS knows the name, write it into `/etc/hosts` on the machine you test from:

```sh
echo '127.0.0.1 vcon.example.com' | sudo tee -a /etc/hosts
```

```text
127.0.0.1 vcon.example.com
```

Ask the server how it is, with the key for monitoring:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

The answer has no line end, so your prompt can stand right behind it.

**Your server runs.** Without a key it tells nobody anything:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health
```

```text
{"status":401,"title":"A valid bearer key is needed","type":"https://vcon-server.com/problems/unauthorized"}
```

`--cacert` tells `curl` to trust the certificate made above. With one from a public
authority, leave it out.

You can go to [store your first vCon](@/docs/first-vcon.md) now. The rest of this page is for
later.

## Stop it and start it again

Nothing is lost when the server stops, not even when the power fails: what it has answered
is on the disk. A stop can take a while, if it is erasing something large at the time: see
[stopping](@/docs/operations.md#stopping). With systemd, the number counts each time it was
stopped:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
sudo journalctl -u vcon-server -o cat | grep -c 'vcon_server::serve: stopped'
```

```text
1
```

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Without systemd, press Ctrl-C in the server's terminal, or use this from another one. It
stops the server of this configuration and no other:

<!-- docs-test: only no-systemd service -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

Then start it as before:

<!-- docs-test: only no-systemd service; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

The tenant and the keys are still there:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

## Remove it

You only wanted to try it? This takes all of it off a machine with systemd. **It deletes every
stored vCon and the master key. Nobody can bring them back.**

<!-- docs-test: skip it removes the server that the next pages need -->
```sh
sudo systemctl disable --now vcon-server
sudo rm /etc/systemd/system/vcon-server.service /etc/security/limits.d/vcon-server.conf
sudo systemctl daemon-reload
sudo rm -r /var/lib/vcon-server /etc/vcon-server /usr/local/share/vcon-server
sudo rm /usr/local/bin/vcon-server
sudo userdel vcon
sudo sed -i '/ vcon\.example\.com$/d' /etc/hosts
```

The download and your `.vcon` files are still in the folder you worked in. For a server that was
in real use, follow [uninstall vcon-server](@/docs/uninstall.md): it says what to keep, and what
to do about backups.

## When it does not start

`sudo journalctl -u vcon-server -n 20` shows why. Without systemd the reason is in the
terminal.

| What it says | What to do |
|---|---|
| `the listening address cannot be bound: Address already in use` | Another program has port 8443. `sudo ss -ltnp \| grep 8443` names it. Stop it, or write another port into `listen` and into each URL of these pages |
| `memory cannot be locked: Cannot allocate memory (os error 12)` | Did you type the command yourself? Then begin it with `sudo -u vcon`. Otherwise [allow it to lock its memory](#allow-it-to-lock-its-memory). In the service it is the line `LimitMEMLOCK=infinity` |
| `Permission denied (os error 13)`, for the data directory or a tenant | A command was run as root. Give the files back with the command below |
| The name of a setting | That line of `vcon-server.toml` is wrong. [Configuration](@/docs/configuration.md) explains it |
| The master key is not the one of the data directory | The file `master.key` was replaced. Put the right copy back |
| Another server holds the data directory | It runs already: `systemctl status vcon-server` |
| A tenant's data is not all under its current key | A [key rotation](@/docs/rotate-keys.md) stopped half way. Run it again. `vcon-server check` names the tenants |

Give the files back to the service account:

<!-- docs-test: skip a repair, for after a command was run as root -->
```sh
sudo chown -R vcon:vcon /var/lib/vcon-server
```

After each repair, start it again with `sudo systemctl restart vcon-server`.

## When a request fails

This table is for this page and for every guide that comes after it:

| What you see | Cause | What to do |
|---|---|---|
| `curl: (6) Could not resolve host` | This machine does not know the server's name | Write it into `/etc/hosts`, as in [check that it answers](#check-that-it-answers) |
| `curl: (7) Failed to connect` | Nothing listens at that address and port | Is the server running? Is the port the one in `listen`? Then see [when it does not start](#when-it-does-not-start) |
| `curl: (60) SSL certificate problem` | `curl` does not trust the certificate | Give it `--cacert /usr/local/share/vcon-server/ca.pem`, the copy from [get a certificate](#get-a-certificate) |
| `curl: (60) SSL: no alternative certificate subject name matches` | The certificate is for another name than the one in the URL | Use the name that the certificate was made for |
| `401`, [`unauthorized`](@/problems/unauthorized.md) | No key, an unknown one or a revoked one. Often the variable is empty, because this is a new shell | `echo "${#MONITOR}"` must print `64`. If it does not, set the variable from your password store. Or make a new key [with the command above](#make-the-first-tenant-and-its-keys); for a key of a tenant, set `TENANT` first. The old key stays valid until you [revoke it](@/docs/rotate-keys.md) |
| `401`, [`key-expired`](@/problems/key-expired.md) | The key is past its end | Make a new one: see [key expiry](@/docs/operations.md#key-expiry) |
| `403`, [`forbidden`](@/problems/forbidden.md) | The key may not do this | `GET /key` with this key shows what it may do. See [tenants and keys](@/docs/tenants-and-keys.md) |
| `503`, [`unavailable`](@/problems/unavailable.md) | The server cannot do it now | Wait and repeat. If it stays, look into the log |

Every other error has its own page, and `type` in the answer is its address. All of them are
under [problem types](@/problems/_index.md).

## Next

- [Store your first vCon](@/docs/first-vcon.md): store one and read it back.
- [Get a Let's Encrypt certificate](@/docs/lets-encrypt.md): one that every client trusts.
- [Back up and restore](@/docs/backup-and-restore.md): do this before real data arrives.
