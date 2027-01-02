+++
title = "Store sipnab's calls"
description = "Store every phone call on a line as a vCon: sipnab watches the SIP traffic and sends each finished call to the server, with a key that may only write."
weight = 15

[extra]
group = "how-to"
recording_law = true
+++

[sipnab](https://github.com/NormB/sipnab) watches phone traffic (SIP and RTP) and writes each
call as a [vCon](@/docs/glossary.md#vcon). This page sends those vCons to your server, so that each call is stored
a few seconds after it ends.

```text
phones ⇄ SIP server          sipnab                         vcon-server
              │                 │                               │
              └── its traffic ──► 1. capture: a file per call   │
                                │ 2. forwarder: sends each file ─► stores it
```

You set up two services: the capture, which writes each call to a directory, and the forwarder,
which sends the files. If the server is down, the files wait. At the end you make a test call and
read it back.

## What the vCon holds

sipnab only listens. The phones and the SIP server do not change. The vCon says who called whom
and when, holds the SIP messages, and holds the sound of the call when sipnab can hear it:

| The call | Its sound in the vCon |
|---|---|
| The sound passes the host of sipnab, not encrypted | yes, one channel for each side |
| The phones send the sound straight to each other, past that host | no |
| The sound is encrypted (SRTP), and sipnab has no key for it | no |
| The call is longer than [about ten minutes](#long-calls) | no, until you raise two limits |

A call without sound is stored all the same.

## Before you start

- A running server, set up as in [getting started](@/docs/getting-started.md),
  with the [tenant](@/docs/glossary.md#tenant) `acme`, and the certificate's copy for clients at
  `/usr/local/share/vcon-server/ca.pem`.
- A Debian or Ubuntu host with systemd that sees the SIP traffic: the SIP
  server's own host, or one on a mirror port. Here it is the server's host
  and the calls are on its loopback interface. On another host, copy
  `ca.pem` there, and let it reach port 8443 of the server.
- One shell for every step: later steps use variables that earlier steps set.

This page uses sipnab 0.6.10 and, for the test call, SIPp 3.7.3 on Debian 13.

```sh
URL=https://vcon.example.com:8443
CA=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
```

## Install sipnab

Download sipnab's Debian package for this machine and the checksums of its release, and compare
them. Do not take the package whose name ends in `-noaudio`: it cannot write the small sound
format (Opus) that this page uses.

```sh
SIPNAB_VERSION=0.6.10
DEB=sipnab_${SIPNAB_VERSION}_$(dpkg --print-architecture).deb
curl -fsSLO https://github.com/NormB/sipnab/releases/download/v$SIPNAB_VERSION/$DEB
curl -fsSLO https://github.com/NormB/sipnab/releases/download/v$SIPNAB_VERSION/SHA256SUMS.txt
sha256sum -c SHA256SUMS.txt --ignore-missing
```

```text
sipnab_<version>_<cpu>.deb: OK
```

Install it. The package makes the account `sipnab` and installs the unit
`sipnab.service`, stopped:

```sh
sudo apt-get install -y -qq "./$DEB" >/dev/null
```

`sipnab --version` lists `vcon` and `opus` among the features:

```sh
sipnab --version | head -n 1
sipnab --version | head -n 1 | grep -o -w -e vcon -e opus
```

```text
sipnab 0.6.10 (v0.6.10 <commit>) features: <features>
vcon
opus
```

## Make a key that may only write

The forwarder only stores vCons, so its key has the one [scope](@/docs/glossary.md#scope) `write`: it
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
an INVITE, with its sound. sipnab writes a call once it has ended and been quiet for five
seconds, about ten seconds after its last message. Save it as
`sipnab.toml`:

<!-- docs-test: file sipnab.toml -->
```toml
[[vcon.rule]]
name = "vcon-server"
when = "method == 'INVITE'"
dir = "/var/lib/sipnab/vcon"
audio = "inline"
audio_format = "opus"
grouping = "call"
```

- **`audio = "inline"`** puts the sound into the vCon. Without this line there is none.
- **`audio_format = "opus"`** makes it about a fifth of the size of a WAV file.
- **`grouping = "call"`** is for a telephone system (PBX) such as Asterisk or FreeSWITCH. There
  each call has two parts: one from the caller to the PBX, one from the PBX to the other phone.
  With this line both are in one vCon, each with its own recording. Without it you get two vCons
  for each call.

sipnab joins two parts when the PBX passes an identifier from one to the other. If yours passes
none, sipnab goes by the time, and can join two calls that have nothing to do with each other.
Look at some of your own calls first. sipnab's page
[Calls through a PBX or a B2BUA](https://github.com/NormB/sipnab/blob/main/docs/vcon-rules.md#calls-through-a-pbx-or-a-b2bua)
says how. If calls are joined wrongly, leave the line out.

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
answers on port 5060, another calls it from port 5061, plays a short recording
and hangs up after about nine seconds. Both are on the loopback interface, which
the capture sees. The caller needs `sudo`, because it sends the sound through a
raw socket:

```sh
sudo apt-get install -y -qq sip-tester >/dev/null
mkdir -p pcap
ln -sf /usr/share/sip-tester/*.pcap pcap/
sipp -sn uas -i 127.0.0.1 -p 5060 -min_rtp_port 7000 -rtp_echo -nostdin >/dev/null &
sudo sipp -sn uac_pcap -i 127.0.0.1 -p 5061 -m 1 -nostdin 127.0.0.1:5060 >/dev/null 2>&1 && echo "1 call made"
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
itself as an observer. The dialog is the call, with its sound:

```sh
jq -c '[.parties[] | .name // .role]' stored.vcon
jq -c '[.dialog[] | {type, mediatype, sound: ((.body // "") | length > 1000)}]' stored.vcon
```

```text
["sipp","service","observer"]
[{"type":"recording","mediatype":"audio/ogg","sound":true}]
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

A second call is delivered with the new key. This one has no sound, which is enough for the test:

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

## Long calls

Two limits say how long a call can be. Nothing warns you at the phone: a call over the first
limit is stored **without its sound**.

| Limit | Where | Default | Enough for |
|---|---|---|---|
| `max_inline_media_mib` | the rule in `sipnab.toml`, for each part of a call | 5 MiB | about 10 minutes as Opus, 2 minutes as WAV |
| [`limits.body`](@/docs/configuration.md) | the server, for the whole vCon | 16 MiB | a PBX call with two parts of 5 MiB |

For calls of up to an hour through a PBX, by calculation: set `max_inline_media_mib = 32` in the
rule, and on the server

```toml
[limits]
body = 67108864
```

Raise the server's limit first, and restart both. If the server's limit is too low, it refuses
the vCon with `413`, and the forwarder puts it into `failed/`. If you
[search](@/docs/search-text.md), raise `search.max_vcon_bytes` to the same number: a search leaves
out a larger vCon, and counts it.

## When a step fails

- **The vCon has no sound:** ask it why. This prints `carried` when the sound is there,
  `refused-over-budget` when the call was [too long](#long-calls), and `not-considered` when the
  rule has no `audio` line. Anything else means that sipnab saw no sound it could read: see
  [what the vCon holds](#what-the-vcon-holds).

  ```sh
  jq -r '.attachments[] | select(.purpose == "sipnab-capture-completeness") | .body
    | (if type == "string" then fromjson else . end) | .media' stored.vcon
  ```

  ```text
  carried
  ```


- **`FAILED` after the download:** the file is not the one of the release. Download it again. If it
  fails again, do not install it.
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

The two services stay, and go on storing calls. Delete the files of this page:

```sh
rm -f "$DEB" SHA256SUMS.txt sipnab.toml stored.vcon
rm -r pcap
unset SIPNAB_VERSION DEB SENT READER OLD_ID KEY_ID
```

## Next

- [Which law applies when you record calls](@/docs/recording-law.md): read it before you store real
  calls.
- [Find the calls in which a word was said](@/docs/search-text.md).
- [Back up the server](@/docs/backup-and-restore.md).
