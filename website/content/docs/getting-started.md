+++
title = "Getting started"
description = "From an installed binary to a running server: the service account, memory locking, the master key, a certificate, the configuration, the first tenant and its keys, and the server started under systemd or in the foreground."
weight = 11

[extra]
group = "start"
recording_law = true
+++

This page takes a host with `vcon-server` installed to a running server that
answers a health check. Paste the commands in order, in one shell:
later steps use shell variables that earlier steps set. CI runs
the page from top to bottom on each change, in containers built for CI
with this page's packages already installed: Debian 13 and Fedora 44,
each with the server in the foreground, and Debian 13 under systemd.

## Before you start

- **The binary.** `vcon-server --version` prints its version. If it does
  not, follow [install](@/docs/install.md) first.
- **`sudo`, `curl`, `openssl` and `jq`.** The steps below use all four. A
  minimal Debian or Ubuntu has none of them. As root, on Debian or Ubuntu:

  <!-- docs-test: only apt -->
  ```sh
  apt-get update -qq
  apt-get install -y -qq sudo curl openssl jq ca-certificates >/dev/null
  ```

  On Fedora, as root. There, `diffutils` provides `cmp`, which compares a
  vCon read back with the one sent:

  <!-- docs-test: only dnf -->
  ```sh
  dnf install -y -q sudo curl openssl jq diffutils
  ```

- **A name for the server.** Clients reach the server by a DNS name that its
  certificate holds. This page uses `vcon.example.com`. Write your own name
  wherever it appears.

## Make the service account and its directories

The server runs as its own account, `vcon`. That account owns the data
directory and the files in `/etc/vcon-server`:

```sh
sudo useradd --system --user-group --no-create-home --home-dir /var/lib/vcon-server --shell /usr/sbin/nologin vcon
sudo install -d -m 0700 -o vcon -g vcon /var/lib/vcon-server
sudo install -d -m 0700 -o vcon -g vcon /etc/vcon-server
```

The server makes everything inside the data directory.

## Allow it to lock its memory

At start the server locks all of its memory, so that no key or vCon body can
reach swap, and it turns core dumps off. It refuses to start if it cannot
lock its memory. Every other `vcon-server` command that reads a key does the same, so the
account that runs them needs the same allowance. The
[systemd unit](#start-it-with-systemd) below allows it for the server. For
the commands you run by hand, allow it for the `vcon` account:

```sh
echo 'vcon - memlock unlimited' | sudo tee /etc/security/limits.d/vcon-server.conf
```

```text
vcon - memlock unlimited
```

`sudo -u vcon` then applies it, through `pam_limits`. Check it:

```sh
sudo -u vcon bash -c 'ulimit -l'
```

```text
unlimited
```

Where the limit stays too small, every command stops with this error:

```text
vcon-server: memory cannot be locked: Cannot allocate memory (os error 12); allow it, for example LimitMEMLOCK=infinity
```

In a container, the limits file cannot raise the limit past the container's
own. Start the container with `--ulimit memlock=-1`, as
[running it in a container](@/docs/container.md) shows.

Run every command as `vcon`, with `sudo -u vcon`, never as root. A command
run as root leaves files in the data directory that `vcon` cannot open. The
server then refuses to start, with
`the data directory cannot be locked: Permission denied (os error 13)`, or,
for a tenant made as root,
`1 tenant catalog(s) cannot be opened: Permission denied (os error 13)`.
`vcon-server check` names the path. Give the files back to `vcon`:

<!-- docs-test: skip a repair, for after a command was run as root -->
```sh
sudo chown -R vcon:vcon /var/lib/vcon-server
```

## Make the master key

The master key is a file of exactly 32 random bytes. It wraps every tenant
key and opens the server's own catalog, so whoever holds it can read
everything. Keep it on the server, readable only by the service account, and
back it up apart from the data (see [back up and restore](@/docs/operations.md#back-up-and-restore)).

```sh
head -c 32 /dev/urandom | sudo -u vcon tee /etc/vcon-server/master.key >/dev/null
sudo chmod 0400 /etc/vcon-server/master.key
sudo stat -c '%a %U %s' /etc/vcon-server/master.key
```

```text
400 vcon 32
```

The server refuses to start with a file of any other length. It also
refuses a key other than the one it made the data directory under.

The key's id is the first 16 hexadecimal digits of its SHA-256. It is the
`master_key_id` that `vcon-server rekey master` prints. Label each copy of
the key with it:

```sh
sudo sha256sum /etc/vcon-server/master.key | cut -c1-16
```

```text
<master key id>
```

## Get a certificate

The API is served over TLS only, with HTTP/2 and HTTP/1.1. There is no plain
HTTP mode, not for this machine or behind a proxy either
([why](@/docs/security.md#on-the-wire)). The server needs
a PEM certificate chain and its PEM private key, readable by the service
account. For a free certificate that every client already trusts, finish
this page with the one made below, then follow
[get a Let's Encrypt certificate](@/docs/lets-encrypt.md): certbot gets it,
and a hook installs it and each renewal for the server. With a certificate
from another certificate authority or ACME client, install the two files as
`cert.pem` and `key.pem`:

<!-- docs-test: skip the run makes a certificate below instead -->
```sh
sudo install -m 0400 -o vcon -g vcon fullchain.pem /etc/vcon-server/cert.pem
sudo install -m 0400 -o vcon -g vcon privkey.pem /etc/vcon-server/key.pem
```

The server reads them at start only. After a renewal, install the new files
and restart it.

To try the server before you have a certificate, or on a private network,
make one for the name that clients use. Since 0.6.6, one command makes
`cert.pem`, its key `key.pem`, which only its owner can read, and `ca.pem`,
the certificate authority that clients are to trust:

<!-- docs-test: only !release -->
```sh
sudo -u vcon vcon-server cert create --name vcon.example.com --dir /etc/vcon-server
```

```text
{"algorithms":["ECDSA P-256","ML-DSA-65"],"ca":"/etc/vcon-server/ca.pem","cert":"/etc/vcon-server/cert.pem","expires_at":"<expiry>","key":"/etc/vcon-server/key.pem","names":["vcon.example.com"]}
```

Since 0.7.1 each file holds two: one with ECDSA, and one with ML-DSA, a
post-quantum signature (FIPS 204), for clients that check it.
The certificates expire on the date shown, 90 days on;
[the command line](@/docs/command-line.md#certificates) shows how to set
another, and how to name more than one name or an address. The command
overwrites nothing: to make new ones, move the three files away
first.

Release 0.6.5 and earlier do not have the command. With them, `openssl`
makes a self-signed certificate, which is its own authority. By default `openssl req -x509` marks the
certificate as a certificate authority (`CA:TRUE`), and `vcon-server mcp`
and `vcon-server tui`, which are built on rustls, refuse such a certificate
from a server. The `-addext` options mark it `CA:FALSE`, for signatures, and
for a TLS server:

<!-- docs-test: only release -->
```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 30 \
  -subj /CN=vcon.example.com -addext subjectAltName=DNS:vcon.example.com \
  -addext basicConstraints=critical,CA:FALSE -addext keyUsage=critical,digitalSignature -addext extendedKeyUsage=serverAuth \
  -keyout privkey.pem -out fullchain.pem 2>/dev/null
sudo install -m 0400 -o vcon -g vcon fullchain.pem /etc/vcon-server/cert.pem
sudo install -m 0400 -o vcon -g vcon privkey.pem /etc/vcon-server/key.pem
sudo install -m 0400 -o vcon -g vcon fullchain.pem /etc/vcon-server/ca.pem
```

Clients need `ca.pem` to trust the server, and `/etc/vcon-server` is closed
to every account but `vcon`. Install a copy that every account can read, and
look at what the certificate holds:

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

The `curl` commands on these pages pass the copy with
`--cacert /usr/local/share/vcon-server/ca.pem`, an absolute path, so they work from any
directory. With a certificate from a public certificate authority, leave
`--cacert /usr/local/share/vcon-server/ca.pem` out.

## Write the configuration

The configuration is one TOML file. It must set these keys. Every other
key has a default (see [configuration](@/docs/configuration.md)). Save this
as `vcon-server.toml`:

<!-- docs-test: file vcon-server.toml -->
```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"
```

Each start then logs one warning that recording conversations and keeping
them is regulated, and that determining it is lawful is yours to do. Read
[recording and data-protection law](@/docs/recording-law.md) first; the
[`recording_law.acknowledged`](@/docs/configuration.md#recording-law) key
ends the warning once you have, and does not make a recording lawful.

Install it where the server reads it:

```sh
sudo install -m 0400 -o vcon -g vcon vcon-server.toml /etc/vcon-server/vcon-server.toml
```

## Make the first tenant and its keys

Every vCon belongs to a tenant, and every request carries a bearer key. Make
the first tenant before you start the server: `tenant create` runs only
while no server does. It prints the new tenant's id:

```sh
sudo -u vcon vcon-server tenant create acme --config /etc/vcon-server/vcon-server.toml
```

```text
{"id":"<tenant id>"}
```

Keep the id in a variable for the next steps:

```sh
TENANT=$(sudo -u vcon vcon-server tenant list --config /etc/vcon-server/vcon-server.toml | jq -r 'select(.name == "acme") | .id')
echo "$TENANT"
```

```text
<tenant id>
```

Then make three keys. Each `key create` prints one JSON line, such as
`{"expires_at":"2027-03-18T03:44:36Z","id":"5b0c3f9a1d2e4f60","token":"vcs_5b0c3f9a1d2e4f60_…"}`.
The commands below keep each token in a variable. The server shows a token
this once and keeps only its hash, so store each one where its holder keeps
secrets.

- An **operator key** (scope `admin`) manages tenants and keys over the
  [admin routes](@/docs/http-api.md#admin). It never reaches a vCon.
- A **write** key, `recorder-1`, for a producer that stores vCons.
- A **metrics** key, `monitor`, for the [health check](@/docs/operations.md#health-checks):
  an operator key with only the `metrics` scope. `GET /health` answers any
  valid key, so the monitor needs no access to a tenant: a leaked
  monitoring key reads no vCon and changes nothing.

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

**Keys expire.** A key lives 90 days unless `key create` is given
`--expires-days <n>` (1 to 365) or `--no-expiry`; the configuration's
[`keys.no_expiry`](@/docs/configuration.md) can refuse keys with no expiry.
From its `expires_at` on, every request with the key is refused with `401`
[`key-expired`](@/problems/key-expired.md), so the recorder above stops
storing on day 90 unless it has a new key by then. Each key's expiry:

```sh
sudo -u vcon vcon-server key list --config /etc/vcon-server/vcon-server.toml | jq -r '"\(.label) \(.expires_at)"'
```

```text
ops <expiry>
recorder-1 <expiry>
monitor <expiry>
```

Since 0.6.1, from a set number of days before a key expires, the server
logs a warning that names it once a day, and `GET /metrics` counts it in
`vcon_keys_expiring_soon`. Release 0.6.1 warns 14 days before; since 0.6.2
the period is the setting
[`keys.expiry_warning_days`](@/docs/configuration.md), 31 days by default.
Release 0.6.0 does not warn: list the keys with
`key list` and watch their `expires_at`.
[Key expiry](@/docs/operations.md#key-expiry) shows how to replace a key
before then.

`key create` also runs while the server runs. Once the server runs, more
tenants come from `POST /admin/tenants`, with the operator key. See the
[admin routes](@/docs/http-api.md#admin). The
[command line](@/docs/command-line.md) and
[tenants and keys](@/docs/tenants-and-keys.md) pages describe every command
and scope.

## Start it with systemd

On a host with systemd, save this unit as
`/etc/systemd/system/vcon-server.service`. `LimitMEMLOCK=infinity` allows
the server to lock its memory; [locked memory](@/docs/operations.md#locked-memory)
gives the sum for a finite limit. `TimeoutStopSec=10min` gives a stop time to
let a purge sweep or pack run finish the item it is on, such as a pack
file's upload to a slow bucket, in place of systemd's 90 seconds; see
[stopping](@/docs/operations.md#stopping). The last three settings of
`[Service]` keep the server apart from the rest of the host: a `/tmp` of its
own, no way to gain privileges, and `/usr`, `/boot` and `/etc` read-only. A
unit you made from an earlier version of this page can take them as they are:

<!-- docs-test: only systemd; file /etc/systemd/system/vcon-server.service -->
```ini
[Unit]
Description=vcon-server
After=network-online.target

[Service]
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

Start it, now and at each boot:

<!-- docs-test: only systemd -->
```sh
sudo systemctl daemon-reload
sudo systemctl enable --now vcon-server
```

The server logs structured lines to standard error, which the journal keeps.
It logs `serving` once it listens, then the first purge sweep's line, a line
per request, and `stopped` after SIGTERM or SIGINT. The audit checkpoint
job logs an `audit_checkpoint n=<n> root=<hex> hash=<hex>` line from
`vcon_server::tenants::checkpoint` each time it signs a server checkpoint,
the first one `audit.checkpoint_interval` after the start (see
[checkpoints and signing keys](@/docs/http-api.md#checkpoints-and-signing-keys)).
Wait for the sweep's line, which comes after `serving`, and show the lines
of `serve`:

<!-- docs-test: only systemd -->
```sh
timeout 30 sh -c 'until sudo journalctl -u vcon-server -o cat | grep -q "purge sweep"; do sleep 1; done'
sudo journalctl -u vcon-server -o cat | grep vcon_server::serve
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
<time>  INFO vcon_server::serve: purge sweep purged=0 <the other counts>
```

`systemctl status vcon-server` shows whether it runs. When it does not,
`journalctl -u vcon-server` shows why.

## Start it without systemd

On a host or in a container without systemd, run the server as `vcon` in
the foreground. The [limits file](#allow-it-to-lock-its-memory) allows it to
lock its memory:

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

It keeps the terminal and logs there. Leave it running, and open a second
terminal for the next steps. To keep it running after you log out, run it
under your init system or a supervisor, with the same command, as `vcon`,
and with a memory-lock limit of `unlimited`. A
[container](@/docs/container.md) is one way.

## When it does not start

It refuses to start, with the reason on standard error, when:

- the configuration is wrong. The error names the key.
- the master key is not the data directory's.
- memory cannot be locked, or core dumps cannot be turned off.
- another server already holds the data directory.
- a tenant's data is not all under its current key, because a key rotation
  stopped part way. Run the rotation again; `vcon-server check` names the
  tenants.

## Check that it answers

The certificate names `vcon.example.com`. Until DNS gives that name to this
host, add it to `/etc/hosts` on the host you test from:

```sh
echo '127.0.0.1 vcon.example.com' | sudo tee -a /etc/hosts
```

```text
127.0.0.1 vcon.example.com
```

Ask for the server's health with the `monitor` key:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

Without a key, the answer is `401`, as an RFC 9457 problem document:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health
```

```text
{"status":401,"title":"A valid bearer key is needed","type":"https://vcon-server.com/problems/unauthorized"}
```

## When a request fails

These are the failures of a request to a running server, on this page and
in every guide that follows it:

| What you see | Cause | What to do |
|---|---|---|
| `curl: (6) Could not resolve host` | The server's name is not in DNS or in `/etc/hosts` on the host you test from | Add it to `/etc/hosts`, as in [check that it answers](#check-that-it-answers) |
| `curl: (7) Failed to connect` | No server listens at that address and port | Check that the server runs (`systemctl status vcon-server`, or the terminal it runs in) and that the URL's port is the one in `listen`; then see [when it does not start](#when-it-does-not-start) |
| `curl: (60) SSL certificate problem` | curl does not trust the server's certificate: `--cacert` is missing or names another certificate | Pass `--cacert /usr/local/share/vcon-server/ca.pem`, the copy [get a certificate](#get-a-certificate) installs |
| `curl: (60) SSL: no alternative certificate subject name matches`, then the name | The URL names the server by a name its certificate does not hold | Use the name the certificate was made for |
| `401`, [`unauthorized`](@/problems/unauthorized.md) | The request has no key, a token the server does not know, or a revoked key. A shell variable that should hold a token is empty when the command that made the key failed, or in a new shell | `echo "${#MONITOR}"` prints `64` for a token; make the key again if it does not |
| `401`, [`key-expired`](@/problems/key-expired.md) | The key is past its `expires_at`, 90 days after it was made unless its maker chose otherwise | Make a new key and give it to the key's holder; see [key expiry](@/docs/operations.md#key-expiry) |
| `403`, [`forbidden`](@/problems/forbidden.md) | The key lacks the scope the route needs | `GET /key` with that key shows its scopes; use a key that holds the scope ([tenants and keys](@/docs/tenants-and-keys.md)) |
| `503`, [`unavailable`](@/problems/unavailable.md) | `server.sqlite` does not answer, or the key's tenant is being removed | See [operations](@/docs/operations.md) |
| A `vcon-server` command stops with `memory cannot be locked` | The account that runs it has no memory-lock allowance | [Allow it to lock its memory](#allow-it-to-lock-its-memory) |

Every other refusal is an RFC 9457 problem document whose `type` is a
page under [problem types](@/problems/_index.md); the page says what
caused it and what to do. The exceptions are the MCP endpoint's own
transport errors and the console's report route past its rate (a bare
`429`). Since 0.6.1 a path no route serves and a method its route does not
take are problem documents too; 0.6.0 answers them with a bare `404` or
`405`, and a path parameter that is not UTF-8 with a plain-text `400`.

## Stop it and start it again

SIGTERM or SIGINT stops the server. It logs `stopped` and exits. A purge
sweep or pack run that is going finishes the item it is on, such as one
version's purge, and starts no other; see
[stopping](@/docs/operations.md#stopping) for how long that can take. Under
systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
sudo journalctl -u vcon-server -o cat | grep -c 'vcon_server::serve: stopped'
```

```text
1
```

In the foreground, press Ctrl-C in its terminal. From another terminal,
since 0.6.1, `vcon-server stop` sends SIGTERM to the server that holds this
configuration's data directory, waits until it has exited, and prints its
process id. It signals no other process: another `vcon-server` on the same
host, with its own data directory or in a container, keeps running. With
no server running it prints `{"stopped":false}`. Release 0.6.0 has no
`stop`: send the server SIGTERM yourself, with
`sudo pkill -TERM -u vcon -x vcon-server`, which signals every
`vcon-server` the `vcon` account runs on this host. Since 0.6.1:

<!-- docs-test: only no-systemd service -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

Every write is crash-safe, so a kill or a power cut loses at most the
requests not yet answered. Start it again, under systemd. `systemctl start`
returns before the server listens, so the second command waits until it
answers:

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Or in the foreground:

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

## Next

- [Get a Let's Encrypt certificate](@/docs/lets-encrypt.md): a free,
  publicly trusted certificate in place of the one made here, renewed
  automatically, so clients need no CA file.
- [Store your first vCon](@/docs/first-vcon.md): store, read, list and
  delete a vCon, with a key for each scope.
- [Use a server from another machine](@/docs/vcon-client.md): a small
  program that stores, reads, lists, checks and compares vCons, without the
  server installed there.
- [The how-to guides](@/docs/how-to.md): keys and scopes, a second tenant,
  key rotation, backups, containers and upgrades.
- [Operations](@/docs/operations.md): the data directory, logs, health
  checks, backups and key rotation.
- [Configuration](@/docs/configuration.md): every key, and its default.
