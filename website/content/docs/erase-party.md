+++
title = "Erase one party's data from a stored vCon"
description = "Erase one party's data from a stored vCon with POST /vcons/{uuid}/erase-party: If-Match and a delete key, the refusal of a shared dialog and its retry, the vCon and its versions after, the audit records, the erasure run again after a restore, and the key rotation that completes the purge."
weight = 48

[extra]
group = "how-to"
+++

`POST /vcons/{uuid}/erase-party`, in releases from 0.4.24, removes one
party's data from the current version of a vCon. The server writes a new
version in which the party is `{}` and the dialogs, analyses and attachments
that are the party's keep only the members that name no content, and
destroys every older version of the vCon in the same commit, as a purge
does. [Per-party erasure](@/docs/per-party-erasure.md) gives the design and
what stays after an erasure; [the HTTP API](@/docs/http-api.md#erasing-one-party-s-data)
gives the route.

A copy made before the erasure, such as a backup, still holds the destroyed
versions until the tenant key and the master key are rotated and the old
master key is destroyed, and a restore from it brings them back. This page
restores such a backup and runs the erasure again with
`vcon-server audit erasures-missing`, then rotates the keys.

CI runs every command on this page against a live server, after
[getting started](@/docs/getting-started.md), and checks each answer.

## Before you start

- A running server of release 0.4.24 or later, set up as in
  [getting started](@/docs/getting-started.md), with the tenant `acme`, and
  the certificate's copy for clients at `/usr/local/share/vcon-server/ca.pem`.
- The vCon to erase from is unsigned and unencrypted, has no `amended_from`
  member (`amended` in a vCon of 0.4.0), and is under no legal hold: the
  server refuses the others.
- One shell for every step: later steps use variables that earlier steps set.

## Make the keys

An erasure needs a key with the `delete` scope. This page also makes a key
that stores and reads, and a `legal` key that lists the versions a vCon
keeps. `key create` runs beside the server:

```sh
URL=https://vcon.example.com:8443
CA=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
WRITER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read --label erase-writer --config $CONFIG | jq -r .token)
ERASER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope delete --label erase-eraser --config $CONFIG | jq -r .token)
LEGAL=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope legal --label erase-legal --config $CONFIG | jq -r .token)
```

## Store a vCon with two versions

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

The first version has two parties, a caller (party 0) and an agent
(party 1), and a text of each. Draft -05 asks that a session list every
dialog; each text here is a session of its own party:

```sh
UUID=$(uuid_v8)
cat > erase-1.vcon <<EOF
{"vcon":"0.5.0","uuid":"$UUID","created_at":"2026-10-27T12:00:00Z","subject":"a call","parties":[{"tel":"+15555550101","name":"Caller Example"},{"mailto":"agent@example.com","name":"Agent Example"}],"sessions":[{"start":"2026-10-27T12:00:01Z","parties":[0],"dialog":[0]},{"start":"2026-10-27T12:00:02Z","parties":[1],"dialog":[1]}],"dialog":[{"type":"text","start":"2026-10-27T12:00:01Z","parties":0,"mediatype":"text/plain","body":"hello from the caller","encoding":"none"},{"type":"text","start":"2026-10-27T12:00:02Z","parties":1,"mediatype":"text/plain","body":"hello from the agent","encoding":"none"}],"attachments":[],"analysis":[]}
EOF
curl -sS -o /dev/null -D erase.headers -w '%{http_code}\n' --cacert $CA "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" --data-binary @erase-1.vcon
TAG=$(sed -n 's/^etag: //p' erase.headers | tr -d '\r')
```

```text
201
```

The second version adds the call's recording, one channel for each party,
in a session of both. The file stays on a media server; the vCon holds its
`url`. A replace needs `If-Match` with the current version's tag:

```sh
jq -c '.dialog += [{"type":"recording","start":"2026-10-27T12:00:03Z","duration":30,"parties":[0,1],"mediatype":"audio/x-wav","url":"https://media.example.com/call.wav","content_hash":"sha512-GLy6IPaIUM1GqzZqfIPZlWjaDsNgNvZM0iCONNThnH0a75fhUM6cYzLZ5GynSbahNBmA_UbvbeNTb9IhDDJVrg"}] | .sessions += [{"start":"2026-10-27T12:00:03Z","parties":[0,1],"dialog":[2]}]' erase-1.vcon > erase-2.vcon
curl -sS -o /dev/null -D erase.headers -w '%{http_code}\n' --cacert $CA -X PUT "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" -H "If-Match: $TAG" --data-binary @erase-2.vcon
TAG=$(sed -n 's/^etag: //p' erase.headers | tr -d '\r')
curl -sS --cacert $CA "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $LEGAL" | jq length
```

```text
200
2
```

The server keeps both versions: the first is hidden, the second current.

Take a backup now, before the erasure, to restore
[below](#run-the-erasure-again-after-a-restore). `backup` runs beside the
server:

```sh
sudo install -d -m 0700 -o vcon -g vcon /backup/vcon-server
BEFORE=/backup/vcon-server/before-erasure-$(date -u +%Y%m%dT%H%M%SZ)
sudo -u vcon vcon-server backup "$BEFORE" --config $CONFIG | jq -c '{tries}'
```

```text
vcon-server: warning: this backup is not sealed: <what that means, and where to read on>
{"tries":1}
```

## Erase party 1

The request names the party by its index in `parties`, and `If-Match`
names the version the index was read from. The agent shares the recording
with the caller, so the server refuses with `409`
[`party-shared`](@/problems/party-shared.md), and lists the shared parts
in `shared`:

```sh
curl -sS --cacert $CA -X POST "$URL/vcons/$UUID/erase-party" \
  -H "Authorization: Bearer $ERASER" -H "If-Match: $TAG" \
  -H "Content-Type: application/json" -d '{"party": 1}' | jq -c '{status, type, shared}'
```

```text
{"status":409,"type":"https://vcon-server.com/problems/party-shared","shared":{"analysis":[],"attachments":[],"dialog":[2],"events":[],"sessions":[]}}
```

Nothing changed. The server cannot take one party's voice out of a
recording, so the choice is to keep the agent's data, or to erase the
recording's content for both parties. `"shared": "erase"` erases it. The
answer holds indices and counts only:

```sh
curl -sS -D erase.headers --cacert $CA -X POST "$URL/vcons/$UUID/erase-party" \
  -H "Authorization: Bearer $ERASER" -H "If-Match: $TAG" \
  -H "Content-Type: application/json" -d '{"party": 1, "shared": "erase"}' | jq -c 'del(.version)'
ERASED=$(sed -n 's/^etag: //p' erase.headers | tr -d '\r')
```

```text
{"erased":{"analysis":[],"attachments":[],"dialog":[1,2],"events":[],"sessions":[],"subject":false},"external":[2],"not_attributed":{"analysis":[],"attachments":[],"subject":true},"party":1,"versions_purged":2}
```

- `erased`: the agent's text (dialog 1) and the recording (dialog 2).
- `external`: dialog 2 had a `url`. The new version drops the link, but the
  file stays on the media server: delete it there.
- `not_attributed`: the vCon still has its `subject`, which belongs to no
  party. Read it: when it names the person, ask for it too, as below.
- `versions_purged`: both older versions were destroyed.

Since 0.7.3 the request can ask for two more things. Each is off unless it
is asked for:

- `"subject": "erase"` erases the vCon's `subject`.
- `"times": "coarse"` cuts each time of the party's parts, and the vCon's
  own, to its day, and rounds each duration up to whole minutes. Other
  parties share a call's time, so this needs `"shared": "erase"` when they
  do. The `uuid` stays as it is, and one of version 7 or 8 holds the time it
  was made.

A party already erased can be named again to ask for them:
`{"party": 1, "shared": "erase", "subject": "erase", "times": "coarse"}`.

The answer's `ETag` names the new version. An erasure sent again with the
old tag is refused with `412`
[`precondition-failed`](@/problems/precondition-failed.md), because that
version is gone.

## Read it back

Party 1 is `{}`, in its place, so the indices of the other parts still
name the right party. The caller and the caller's text are as they were,
the agent's text and the recording have lost their content, and the new
version carries a `redacted_from` member of `type` `party-erasure`, the
member draft -05 has in place of -04's `redacted`. The vCon
keeps one version, the erasure's:

```sh
curl -sS --cacert $CA "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER" -o erased.vcon
jq -c '.parties' erased.vcon
jq -c '[.dialog[] | has("body") or has("url")]' erased.vcon
jq -c '.redacted_from' erased.vcon
curl -sS --cacert $CA "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $LEGAL" \
  | jq -c --arg tag "$ERASED" 'length, (.[0].current and ("\"" + .[0].version + "\"") == $tag)'
```

```text
[{"tel":"+15555550101","name":"Caller Example"},{}]
[true,false,false]
{"type":"party-erasure"}
1
true
```

## Read the audit records

The tenant's log holds the refusal, one `purge` for each version destroyed,
and then the erasure, whose `target` is the uuid, `/` and the party's
index. `audit export` runs beside the server:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -c --arg uuid "$UUID" 'select(.target == $uuid or .target == ($uuid + "/1")) | select(.action == "purge" or .action == "erase_party") | {action, target: (.target | sub("^[^/]*"; "<uuid>")), status}'
```

```text
{"action":"erase_party","target":"<uuid>/1","status":409}
{"action":"purge","target":"<uuid>","status":200}
{"action":"purge","target":"<uuid>","status":200}
{"action":"erase_party","target":"<uuid>/1","status":200}
```

No record holds the party's data: each names the key that asked, the vCon,
the party's index and the version. The erasure's record also states a
`fingerprint` of the party it erased: an HMAC under a key derived from the
tenant key, which names no one without that key.

## Run the erasure again after a restore

A restore from the backup taken before the erasure brings the agent's data
back: it holds both versions and their keys, and none of the records made
after it. `audit erasures-missing` finds the erasure in an export of the log
taken before the restore, checks that the party at its index is the one the
record's fingerprint names, and runs it again. Export the tenant's log
first:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | sudo -u vcon tee /backup/vcon-server/erase-log.jsonl >/dev/null
```

The restore and the command run with the server stopped. Stop it, under
systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
```

Or, without systemd, with `vcon-server stop`, which came in 0.6.1. With
0.6.0 or earlier, stop it with `sudo kill -TERM "$(pidof vcon-server)"`
and wait until `pidof vcon-server` prints nothing.

<!-- docs-test: only no-systemd -->
```sh
# since 0.6.1
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

Put the backup in place of the data directory, as
[back up and restore](@/docs/backup-and-restore.md#restore-the-data-directory)
does:

```sh
sudo mv /var/lib/vcon-server /var/lib/vcon-server.erased
sudo cp -a "$BEFORE" /var/lib/vcon-server
```

The report names the vCon, the party at the record's index, and whether
the record's fingerprint matches that party. It changes nothing, and exits
1 while the erasure is missing:

```sh
sudo -u vcon vcon-server audit erasures-missing --tenant "$TENANT" \
  --log /backup/vcon-server/erase-log.jsonl --config $CONFIG > missing.jsonl || echo "exit $?"
jq -c 'select(.action == "erase_party") | {index, vcon, party, fingerprint, missing}' missing.jsonl
```

```text
vcon-server: 1 thing(s) the restore undid are still undone; see the report
exit 1
{"index":1,"vcon":"live","party":"present","fingerprint":"matches","missing":true}
```

`--apply` runs it again, with the refusals of the route. The record does
not say that the erasure allowed the shared recording, so `--erase-shared`
says it; without it the command reports the `party-shared` refusal:

```sh
sudo -u vcon vcon-server audit erasures-missing --tenant "$TENANT" \
  --log /backup/vcon-server/erase-log.jsonl --apply --erase-shared --config $CONFIG \
  | jq -c 'select(.action == "erase_party") | {index, applied}'
```

```text
{"index":1,"applied":true}
```

The restored log now holds the erasure again, made by the actor `restore`,
with the purge of each version it destroyed:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -c --arg uuid "$UUID" 'select(.actor == "restore") | select(.target == $uuid or .target == ($uuid + "/1")) | {action, status, fingerprint: (.fingerprint != null)}'
sudo rm -rf /var/lib/vcon-server.erased
```

```text
{"action":"purge","status":200,"fingerprint":false}
{"action":"purge","status":200,"fingerprint":false}
{"action":"erase_party","status":200,"fingerprint":true}
```

A record written by 0.4.24 or 0.4.25 has no fingerprint. The command then
runs it again only with `--trust-index`, once you have read the restored
vCon and found the person meant at that index. A party whose fingerprint
differs, as in a vCon replaced after the backup, is never erased by it.

## Complete the purge with a key rotation

The destroyed versions are gone from the live system, but a copy made
before the erasure, such as a backup, still holds them, readable with the
tenant key and the master key of that time. Rotating both keys, then
destroying the old master key, makes such copies unreadable.
[Revoke and rotate keys](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key)
explains each step.

The rotation commands run only with the server stopped, as it is since
the restore above. `check` counts the erasure's two purges among those that wait for a
rotation of the tenant key:

```sh
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == "acme") | {name, purges_awaiting_rotation}'
```

```text
{"name":"acme","purges_awaiting_rotation":2}
```

Rotate the tenant key. `rekey tenant` prints nothing, and the purges no
longer wait:

```sh
sudo -u vcon vcon-server rekey tenant "$TENANT" --config $CONFIG
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == "acme") | {name, purges_awaiting_rotation}'
```

```text
{"name":"acme","purges_awaiting_rotation":0}
```

Rotate the master key in steps, as in
[rotate keys](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key).
**Run one step at a time, and go on only when it printed what this page
shows:** only the last step destroys a key, and it refuses unless every
step before it succeeded. Make a new master key file and check that both
key files are in place:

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

Rotate the master key to it:

```sh
sudo -u vcon vcon-server rekey master --new-master "$NEW_MASTER" --config $CONFIG
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
{"master_key_id":"<new master key id>","next":"point master_key in the configuration at the new key file, start the server, then destroy every copy of the old master key"}
```

Point `master_key` at the new file, and check that everything opens under
it:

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

The erased vCon reads back under the new keys. The erasure that `--apply`
ran again after the restore wrote its own version, whose `updated_at` is
the time it ran, as draft -05 asks; in every other member the vCon is the
one read after the first erasure:

```bash
curl -sS --cacert $CA "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER" -o rotated.vcon
cmp <(jq -c 'del(.updated_at)' rotated.vcon) <(jq -c 'del(.updated_at)' erased.vcon) && echo "the same vCon"
```

```text
the same vCon
```

Destroy the old master key, only if the configuration names the new key,
`check` found everything open under it, and the vCon read back the same;
otherwise nothing is destroyed:

```bash
IN_USE=$(sudo sed -n 's/^master_key = "\(.*\)"$/\1/p' $CONFIG)
if [ "$IN_USE" = "$NEW_MASTER" ] && [ "$IN_USE" != "$OLD_MASTER" ] \
  && [ "$CHECKED" = '{"problems":0}' ] \
  && cmp -s <(jq -c 'del(.updated_at)' rotated.vcon) <(jq -c 'del(.updated_at)' erased.vcon); then
  sudo rm "$OLD_MASTER" && echo "the old master key is destroyed"
else
  echo "nothing destroyed: a step above did not finish; keep $OLD_MASTER"
fi
```

```text
the old master key is destroyed
```

Then destroy every other copy of it, backups included.

From this step on, no backup taken before the erasure can be read. Two
copies are out of its reach: a Parquet export made at the metadata level
`full` holds names, numbers and addresses in clear, so find the files by the
`export` records of the tenant's log and remove them
([exports](@/docs/export-parquet.md)); and with the root key in OpenBao or
Vault, the backups open until
[the service's key of their time is deleted](@/docs/openbao-transit.md#what-opens-an-old-backup).
The test suite plays the erasure and this rotation end to end
(`crates/vcon-server/tests/rotation.rs`).

## When a step fails

- **A `curl` error, or `401`, `403` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
  The erasure needs the `delete` scope; a key with `write` alone is
  refused `403`.
- **`428` [`precondition-required`](@/problems/precondition-required.md):**
  the request had no `If-Match`. Send the current version's tag, which a
  `GET` of the vCon answers in `ETag`.
- **`503` [`unavailable`](@/problems/unavailable.md) with `Retry-After`:** the
  tenant's catalog was busy or, since 0.7.4, there was no room for the vCon.
  Since 0.7.5 it also says that 16 erasures of the tenant were running, or one
  for each CPU on a server with more. Nothing was erased: send the request again
  after that many seconds.
- **No answer, since your client stopped waiting:** since 0.7.4 the server still
  finishes the erasure. Read the vCon before you send it again; the old tag then
  gets `412`.
- **`412` [`precondition-failed`](@/problems/precondition-failed.md):** the
  tag is not the current version's: a replace or an erasure came first. Read
  the vCon again, check that the index still names the party meant, and send
  its tag.
- **`409` [`party-shared`](@/problems/party-shared.md):** a part the
  erasure would touch names another party too. Send `"shared": "erase"` to
  erase its content for both, or leave the party's data in place.
- **`409` [`immutable`](@/problems/immutable.md) or
  [`under-hold`](@/problems/under-hold.md):** the current version is signed
  or encrypted, or the vCon is under a legal hold. Neither is erased.
- **`404` [`party-not-found`](@/problems/party-not-found.md):** the version
  has no party at that index; indices start at 0.
- **`422` [`erasure-unsupported`](@/problems/erasure-unsupported.md):** the
  vCon has an `amended_from` member (`amended` in a vCon of 0.4.0),
  duplicate member names, or is not one JSON object.
- **`the data directory is in use; stop the server and any other command first`:**
  a rotation command was run while the server runs. Stop it and run the
  command again.
- **`audit erasures-missing` reports `"applied":false`:** its `refused`
  says why. A record with no fingerprint, or one made under a tenant key
  rotated since the backup, needs `--trust-index` once you have read the
  party at that index; a part shared with another party needs
  `--erase-shared`; a hold, a signed vCon or a vCon replaced after the
  backup is not erased.
- **`the master key is not the one server.sqlite was made under`:** after
  `rekey master`, the configuration still names the old key file. Point
  `master_key` at the new one.

## Clean up

Revoke the keys this page made:

```sh
sudo -u vcon vcon-server key list --config $CONFIG | jq -r 'select(.label | startswith("erase-")) | select(.revoked_at == null) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
curl -sS -o /dev/null -w '%{http_code}\n' --cacert $CA "$URL/vcons" -H "Authorization: Bearer $WRITER"
```

```text
401
```
