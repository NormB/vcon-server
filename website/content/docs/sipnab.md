+++
title = "Store sipnab's calls"
description = "Store each call sipnab captures as a vCon: sipnab's Debian package, a key that may only write, a capture rule that writes each call to a spool, the forwarder that posts the spool to vcon-server, a test call with SIPp, the stored vCon read back, and a key replaced without a gap."
weight = 48

[extra]
group = "how-to"
recording_law = true
+++

[sipnab](https://github.com/NormB/sipnab) captures SIP and RTP, and writes
each call it sees as a vCon: an observer's record of the call, with its
parties as the SIP messages named them, its SIP messages and its timing.
It writes each container to a spool directory, and its forwarder, a second
process, posts each one to a store, byte for byte. This page makes
vcon-server that store: a key that may only write, sipnab's capture and its
forwarder as two systemd services, a test call, and the stored vCon read
back.

CI runs every command on this page against a live server, after
[getting started](@/docs/getting-started.md) under systemd, in a Debian 13
container, with sipnab 0.5.286 and SIPp 3.7.3 on the server's host, and
checks each answer.

## Before you start

- A running server, set up as in [getting started](@/docs/getting-started.md),
  with the tenant `acme`, and the certificate's copy for clients at
  `/usr/local/share/vcon-server/ca.pem`.
- A Debian or Ubuntu host with systemd that sees the SIP traffic: the SIP
  server's own host, or one on a mirror port. Here it is the server's host
  and the calls are on its loopback interface. On another host, copy
  `ca.pem` there, and let it reach port 8443 of the server.
- One shell for every step: later steps use variables that earlier steps set.

```sh
URL=https://vcon.example.com:8443
CA=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
```

## Install sipnab

Download sipnab's Debian package for the host's CPU from its GitHub
release, and check it against the SHA-256 that GitHub shows for the asset.
The `-noaudio` package needs only libpcap, and carries the vCon export and
the forwarder (the `vcon` feature); the other package adds sound for the
terminal UI:

```sh
SIPNAB_RELEASE=0.5.286
case "$(dpkg --print-architecture)" in
  amd64) SIPNAB_ARCH=amd64
    SIPNAB_SHA256=34250c6d45a010d488544920d2093542aef81b26dd0377abe5aa1b092cbf9b0f ;;
  arm64) SIPNAB_ARCH=arm64
    SIPNAB_SHA256=1d65f580d7b78d66320a0d776edce370db862a60b25eb886c56057d0c76b6c6e ;;
esac
curl -fsSL --retry 5 --retry-all-errors -o sipnab.deb \
  "https://github.com/NormB/sipnab/releases/download/v$SIPNAB_RELEASE/sipnab_${SIPNAB_RELEASE}_$SIPNAB_ARCH-noaudio.deb"
printf '%s  %s\n' "$SIPNAB_SHA256" sipnab.deb | sha256sum -c
```

```text
sipnab.deb: OK
```

Install it. The package makes the account `sipnab` and installs the unit
`sipnab.service`, stopped:

```sh
sudo apt-get install -y -qq ./sipnab.deb >/dev/null
```

`sipnab --version` lists `vcon` among the features:

```sh
sipnab --version | head -n 1
sipnab --version | head -n 1 | grep -o -w vcon
```

```text
sipnab 0.5.286 (v0.5.286 5c30930a) features: <features>
vcon
```

## Make a key that may only write

The forwarder only stores vCons, so its key has the one scope `write`: it
may store a vCon and replace one, set and revoke a vCon's
[consent record](@/docs/http-api.md#reading-under-consent) and renew a vCon,
and is refused every read, list and delete. Like every new key, it expires in 90 days (see
[replace the key](#replace-the-key)). `key create` runs beside the server:

```sh
SIPNAB_KEY=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --label sipnab \
  --config $CONFIG | jq -r .token)
```

The forwarder reads the header it sends from a file that only its account
may read; sipnab refuses one that other users can read. Write it, and drop
the key from the shell:

```sh
printf 'Authorization: Bearer %s\n' "$SIPNAB_KEY" \
  | sudo install -m 0600 -o sipnab -g sipnab /dev/stdin /etc/sipnab/vcon-forward.auth
unset SIPNAB_KEY
sudo stat -c '%a %U %n' /etc/sipnab/vcon-forward.auth
```

```text
600 sipnab /etc/sipnab/vcon-forward.auth
```

## Write each call to a spool

A capture rule, `[[vcon.rule]]`, picks the calls to write with a filter and
names the directory they go to. This one writes every call that starts with
an INVITE. sipnab writes a call once it has ended and been quiet for five
seconds, about ten seconds after its last message. Save it as
`sipnab.toml`:

<!-- docs-test: file sipnab.toml -->
```toml
[[vcon.rule]]
name = "vcon-server"
when = "method == 'INVITE'"
dir = "/var/lib/sipnab/vcon"
```

The packaged unit runs `sipnab -N -d any`, a capture of every interface, as
the account `sipnab`, which may write only under `/var/lib/sipnab`. It reads
`/etc/sipnab/sipnab.toml`. Install the file there and start the capture:

```sh
sudo install -m 0644 sipnab.toml /etc/sipnab/sipnab.toml
sudo systemctl enable --now sipnab
systemctl is-active sipnab
```

```text
Created symlink '/etc/systemd/system/multi-user.target.wants/sipnab.service' → '/usr/lib/systemd/system/sipnab.service'.
active
```

## Forward the spool to vcon-server

The forwarder is the same binary, run with `--vcon-forward` and the spool:
it posts each container to `--vcon-forward-url` with the header of the
auth file, trusting only the certificate authority of `--vcon-forward-ca`,
and moves the container to `delivered/` inside the spool once the server
answers `2xx` (`201` for a new vCon, `200` for one it already holds).
`--vcon-forward-kind generic` sends to the URL as given, and
`--vcon-forward-content-type application/vcon` names the type vcon-server
stores. Save its unit:

<!-- docs-test: file /etc/systemd/system/sipnab-forward.service -->
```ini
[Unit]
Description=sipnab vCon forwarder to vcon-server
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/bin/sipnab -F --vcon-forward /var/lib/sipnab/vcon \
    --vcon-forward-url https://vcon.example.com:8443/vcons \
    --vcon-forward-kind generic \
    --vcon-forward-content-type application/vcon \
    --vcon-forward-auth-file /etc/sipnab/vcon-forward.auth \
    --vcon-forward-ca /usr/local/share/vcon-server/ca.pem
User=sipnab
Group=sipnab
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
StateDirectory=sipnab sipnab/vcon
StateDirectoryMode=0700
Restart=on-failure
RestartSec=5
RestartPreventExitStatus=3

[Install]
WantedBy=multi-user.target
```

`-F` reads no configuration file: every setting is on the command line. The
unit shares `/var/lib/sipnab` with the capture's, and may write nowhere
else. The forwarder exits when the spool is missing, so `StateDirectory`
makes `/var/lib/sipnab/vcon` before it starts, whether or not the capture
has made it yet. When the server answers `401` or `403`, the forwarder sends
nothing more and exits 3, and `RestartPreventExitStatus=3` leaves it
stopped: every container would draw the same answer. Start it:

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now sipnab-forward
timeout 15 sh -c 'until journalctl -u sipnab-forward -o cat | grep -q "forwarder watching"; do sleep 1; done'
systemctl is-active sipnab-forward
```

```text
Created symlink '/etc/systemd/system/multi-user.target.wants/sipnab-forward.service' → '/etc/systemd/system/sipnab-forward.service'.
active
```

## Make a test call

[SIPp](https://sipp.sourceforge.net/) places a call with no phone: one SIPp
answers on port 5060, another calls it from port 5061, holds the call for a
second and hangs up. Both are on the loopback interface, which the capture
sees:

```sh
sudo apt-get install -y -qq sip-tester >/dev/null
sipp -sn uas -i 127.0.0.1 -p 5060 -nostdin >/dev/null &
sipp -sn uac -i 127.0.0.1 -p 5061 -m 1 -d 1000 -nostdin 127.0.0.1:5060 >/dev/null 2>&1 && echo "1 call made"
kill $!
```

```text
1 call made
```

Wait for the forwarder to deliver it, then look at the spool. `sipnab
--vcon-spool-status` counts the containers waiting, delivered and refused:

```sh
timeout 60 sh -c 'until sudo find /var/lib/sipnab/vcon/delivered -name "*.vcon.json" 2>/dev/null | grep -q .; do sleep 1; done' && echo delivered
sudo sipnab -F --vcon-spool-status /var/lib/sipnab/vcon | jq -c '{pending: (.pending | length), delivered: (.delivered | length), failed: (.failed | length)}'
```

```text
delivered
{"pending":0,"delivered":1,"failed":0}
```

## Read the stored vCon back

The container holds its vCon's uuid. Read the vCon with a key that may
read, and compare it with the container the forwarder sent:

```sh
SENT=$(sudo find /var/lib/sipnab/vcon/delivered -name '*.vcon.json')
UUID=$(sudo jq -r .uuid "$SENT")
READER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label sipnab-check \
  --config $CONFIG | jq -r .token)
curl -sS -o stored.vcon -w '%{http_code}\n' --cacert $CA "$URL/vcons/$UUID" -H "Authorization: Bearer $READER"
sudo cmp stored.vcon "$SENT" && echo "the same bytes"
```

```text
200
the same bytes
```

The parties are the caller and the callee as SIPp named them, and sipnab
itself as an observer; the dialog is the call:

```sh
jq -c '[.parties[] | .name // .role]' stored.vcon
jq -c '[.dialog[] | .type]' stored.vcon
```

```text
["sipp","service","observer"]
["recording"]
```

The forwarder's key holds `write` alone. It is refused a read:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/vcons/$UUID" -H "$(sudo cat /etc/sipnab/vcon-forward.auth)"
```

```text
403
```

## Replace the key

Replace the forwarder's key before it expires, without a gap: make the new
key, put it in the auth file, restart the forwarder, then revoke the old
key:

```sh
OLD_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -r 'select(.label == "sipnab" and .revoked_at == null) | .id')
sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --label sipnab --config $CONFIG \
  | jq -r '"Authorization: Bearer " + .token' \
  | sudo install -m 0600 -o sipnab -g sipnab /dev/stdin /etc/sipnab/vcon-forward.auth
sudo systemctl restart sipnab-forward
sudo -u vcon vcon-server key revoke "$OLD_ID" --config $CONFIG
sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -c 'select(.label == "sipnab") | {revoked: (.revoked_at != null)}' | sort
```

```text
{"revoked":false}
{"revoked":true}
```

A second call is delivered with the new key:

```sh
sipp -sn uas -i 127.0.0.1 -p 5060 -nostdin >/dev/null &
sipp -sn uac -i 127.0.0.1 -p 5061 -m 1 -d 1000 -nostdin 127.0.0.1:5060 >/dev/null 2>&1 && echo "1 call made"
kill $!
timeout 60 sh -c 'until [ "$(sudo find /var/lib/sipnab/vcon/delivered -name "*.vcon.json" | wc -l)" -ge 2 ]; do sleep 1; done' && echo delivered
sudo sipnab -F --vcon-spool-status /var/lib/sipnab/vcon | jq -c '{delivered: (.delivered | length), failed: (.failed | length)}'
```

```text
1 call made
delivered
{"delivered":2,"failed":0}
```

## When the server refuses the key

A revoked or expired key stops the forwarder, and the calls wait in the
spool. Revoke the forwarder's key and make a call:

```sh
KEY_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -r 'select(.label == "sipnab" and .revoked_at == null) | .id')
sudo -u vcon vcon-server key revoke "$KEY_ID" --config $CONFIG
sipp -sn uas -i 127.0.0.1 -p 5060 -nostdin >/dev/null &
sipp -sn uac -i 127.0.0.1 -p 5061 -m 1 -d 1000 -nostdin 127.0.0.1:5060 >/dev/null 2>&1 && echo "1 call made"
kill $!
timeout 60 sh -c 'until systemctl is-failed -q sipnab-forward; do sleep 1; done' && echo stopped
systemctl show -p ExecMainStatus -p NRestarts sipnab-forward
sudo sipnab -F --vcon-spool-status /var/lib/sipnab/vcon | jq -c '{pending: (.pending | length), delivered: (.delivered | length)}'
```

```text
1 call made
stopped
NRestarts=0
ExecMainStatus=3
{"pending":1,"delivered":2}
```

The forwarder exited 3 after the server's `401`, and systemd left it
stopped. Write a new key and restart it; the call waiting is delivered:

```sh
sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --label sipnab --config $CONFIG \
  | jq -r '"Authorization: Bearer " + .token' \
  | sudo install -m 0600 -o sipnab -g sipnab /dev/stdin /etc/sipnab/vcon-forward.auth
sudo systemctl restart sipnab-forward
timeout 60 sh -c 'until [ "$(sudo find /var/lib/sipnab/vcon/delivered -name "*.vcon.json" | wc -l)" -ge 3 ]; do sleep 1; done' && echo delivered
```

```text
delivered
```

## When a step fails

- **`sipnab.deb: FAILED`:** the download is not the release's package.
  Download it again; a second failure means the file was changed, so do not
  install it.
- **`systemctl is-active sipnab-forward` answers `failed`, and
  `sudo journalctl -u sipnab-forward` names `401` or `403`:** the server
  refused the key in the auth file: it is revoked, expired, mistyped, or
  has no `write` scope. The containers wait in the spool. Write a new key
  as in [replace the key](#replace-the-key), then start the forwarder with
  `sudo systemctl restart sipnab-forward`.
- **A container in `failed/`:** the server refused it with a `4xx` other
  than `401` or `403`. The record beside it, `<name>.error.json`, holds the
  status and the server's answer; the
  [HTTP API](@/docs/http-api.md) names each problem type.
- **The forwarder logs a certificate error:** `--vcon-forward-ca` does not
  name the certificate authority that signed the server's certificate, or
  the URL's host is not a name in that certificate.
- **No container after a call:** the capture did not see the call, or the
  call has not ended. `sudo journalctl -u sipnab` says what sipnab captured;
  a call that never ends is written once it has been quiet for 120 seconds.

## Clean up

```sh
rm -f sipnab.deb sipnab.toml stored.vcon
unset SIPNAB_RELEASE SIPNAB_ARCH SIPNAB_SHA256 SENT READER OLD_ID KEY_ID
```
