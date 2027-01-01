+++
title = "Erase one party's data from a stored vCon"
description = "When a person asks you to erase their data: take one person out of a stored vCon, keep the rest, and make sure that no backup brings the data back."
weight = 46

[extra]
group = "how-to"
+++

A person asks you to erase their data. They are in a stored vCon, together with somebody else.
One request takes that person out and keeps the rest.

| Data | After the erasure |
|---|---|
| The person's name, number and address | gone |
| What the person said or wrote | gone |
| A recording of both people | gone for both, if you allow it; otherwise the request is refused |
| All older versions of the vCon | destroyed, at once |
| The other people and their parts | as before |
| **Backups made before** | **still hold everything**, until you [rotate the keys](#complete-the-purge-with-a-key-rotation) |
| Files at a `url`, exports, copies at other programs | not touched: delete them there |

**An erasure cannot be undone.** And it is complete only when no old backup can be read any more.
This page does both parts, on a test vCon. [Per-party erasure](@/docs/per-party-erasure.md)
explains what goes and what stays in detail.

To remove a whole vCon instead, delete it: see
[retention and legal holds](@/docs/retention-and-holds.md).

## First, find the person's vCons

This page starts with a vCon whose uuid you know. **The server has no command yet that lists
every vCon of a person.** [Search](@/docs/search-text.md) finds many of them, but not all. Plan
for what it leaves out:

| Not found by a search | What you can do today |
|---|---|
| A number, name or address written in another form: a search for `+15555550101` does not find `+1-555-555-0101` | search for each form that your programs write |
| vCons older than the window, 31 days for each call (up to 366, if you set it) | go through the years, window by window |
| Where the tenant requires consent: vCons whose consent was **withdrawn** or has expired, that have none, or whose consent does not cover your purpose in full. A person who withdraws consent often asks for erasure next | [list the withdrawn ones](#find-vcons-with-withdrawn-consent) from the audit log, and read them with a `legal` key |
| Encrypted vCons. The server cannot read them; the answer counts them | ask the program that holds the key |
| What is in an attachment, and a recording that has no transcript | read the vCon |
| Deleted vCons whose retention has not ended | look for the person in your own records |

So also ask the systems that know the person, such as the telephone system or the customer
records, for their calls. Write down what you could not look into, and say so in your answer to
the person.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

The last two parts stop the server, restore a backup and replace the master key. Do them on a
test server first.

The server refuses to erase from a vCon that is signed or encrypted, that is under a
[legal hold](@/docs/glossary.md#legal-hold), or that has a member `amended_from`.

## Make the keys

The erasure needs a key with the [scope](@/docs/glossary.md#scope) `delete`. The other two keys are for this page: one
stores and reads, and one shows the versions that a vCon keeps:

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
WRITER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read \
  --label erase-writer --config $CONFIG | jq -r .token)
ERASER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope delete \
  --label erase-eraser --config $CONFIG | jq -r .token)
LEGAL=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope legal \
  --label erase-legal --config $CONFIG | jq -r .token)
```

## Find vCons with withdrawn consent

Skip this if your tenant does not [require consent](@/docs/http-api.md#reading-under-consent). The
audit log names each vCon whose consent was withdrawn. This prints their uuids, and nothing on a
new server:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -r 'select(.action == "consent_revoke" and .status < 300) | .target' | sort -u
```

Read each with the `legal` key, at `GET /legal/vcons/{uuid}`, and look for the person. A legal read
needs no consent, and the log records it. Consent that expired is not in this list.

## Store a vCon with two versions

The vCon has two people: the caller, who is party 0, and the agent, who is party 1. Each of
them wrote one text. The first line makes a new uuid for this page:

```sh
UUID=01a2b7e8-ad01-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
cat > erase-1.vcon <<END
{
  "vcon": "0.5.0",
  "uuid": "$UUID",
  "created_at": "2026-10-27T12:00:00Z",
  "subject": "a call",
  "parties": [
    {"tel": "+15555550101", "name": "Caller Example"},
    {"mailto": "agent@example.com", "name": "Agent Example"}
  ],
  "sessions": [
    {"start": "2026-10-27T12:00:01Z", "parties": [0], "dialog": [0]},
    {"start": "2026-10-27T12:00:02Z", "parties": [1], "dialog": [1]}
  ],
  "dialog": [
    {"type": "text", "start": "2026-10-27T12:00:01Z", "parties": 0,
     "mediatype": "text/plain", "body": "hello from the caller", "encoding": "none"},
    {"type": "text", "start": "2026-10-27T12:00:02Z", "parties": 1,
     "mediatype": "text/plain", "body": "hello from the agent", "encoding": "none"}
  ]
}
END
curl -sS -o /dev/null -D erase.headers -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" \
  --data-binary @erase-1.vcon
TAG=$(sed -n 's/^etag: //p' erase.headers | tr -d '\r')
```

```text
201
```

The second version adds a recording of both. The recording itself is on a media server, and the
vCon holds its `url`. A new version needs the header `If-Match` with the tag of the version it
replaces:

```sh
jq '.dialog += [{"type": "recording", "start": "2026-10-27T12:00:03Z", "duration": 30,
      "parties": [0, 1], "mediatype": "audio/x-wav",
      "url": "https://media.example.com/call.wav",
      "content_hash": "sha512-GLy6IPaIUM1GqzZqfIPZlWjaDsNgNvZM0iCONNThnH0a75fhUM6cYzLZ5GynSbahNBmA_UbvbeNTb9IhDDJVrg"}]
    | .sessions += [{"start": "2026-10-27T12:00:03Z", "parties": [0, 1], "dialog": [2]}]' \
  erase-1.vcon > erase-2.vcon
curl -sS -o /dev/null -D erase.headers -w '%{http_code}\n' -X PUT "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" -H "If-Match: $TAG" \
  --data-binary @erase-2.vcon
TAG=$(sed -n 's/^etag: //p' erase.headers | tr -d '\r')
curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $LEGAL" | jq length
```

```text
200
2
```

The server keeps both versions: the first is hidden, the second current.

Make a backup now. It shows [below](#run-the-erasure-again-after-a-restore) what an old backup
does to an erasure:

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

The agent asks for the erasure. The request names the agent by the place in `parties`, counted
from 0. `If-Match` holds the tag of the version you read, so you cannot hit another person by
mistake. The first answer is a refusal, because the agent is in the recording with the caller:

```sh
curl -sS -X POST "$URL/vcons/$UUID/erase-party" \
  -H "Authorization: Bearer $ERASER" -H "If-Match: $TAG" \
  -H "Content-Type: application/json" -d '{"party": 1}' | jq -c '{status, type, shared}'
```

```text
{"status":409,"type":"https://vcon-server.com/problems/party-shared","shared":{"analysis":[],"attachments":[],"dialog":[2],"events":[],"sessions":[]}}
```

Nothing has changed. `shared` lists the parts that belong to somebody else too, here dialog 2.
The server cannot take one voice out of a recording. So you decide: keep it, or erase it for
both. `"shared": "erase"` erases it for both:

```sh
curl -sS -D erase.headers -X POST "$URL/vcons/$UUID/erase-party" \
  -H "Authorization: Bearer $ERASER" -H "If-Match: $TAG" \
  -H "Content-Type: application/json" -d '{"party": 1, "shared": "erase"}' \
  | jq -c 'del(.version)'
ERASED=$(sed -n 's/^etag: //p' erase.headers | tr -d '\r')
```

```text
{"erased":{"analysis":[],"attachments":[],"dialog":[1,2],"events":[],"sessions":[],"subject":false},"external":[2],"not_attributed":{"analysis":[],"attachments":[],"subject":true},"party":1,"versions_purged":2}
```

The answer holds places and numbers, and no data:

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

The agent is now `{}`. The caller and the caller's text are as before. The agent's text and the
recording have no content, and `redacted_from` says why. Only this one version is left:

```sh
curl -sS "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER" -o erased.vcon
jq -c '.parties' erased.vcon
jq -c '[.dialog[] | has("body") or has("url")]' erased.vcon
jq -c '.redacted_from' erased.vcon
curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $LEGAL" \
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

This is your proof for the person who asked. The log shows the refusal, one `purge` for each
version that was destroyed, and the erasure. Its target is the uuid and the place of the party:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -c --arg uuid "$UUID" '
      select(.target == $uuid or .target == ($uuid + "/1"))
      | select(.action == "purge" or .action == "erase_party")
      | {action, target: (.target | sub("^[^/]*"; "<uuid>")), status}'
```

```text
{"action":"erase_party","target":"<uuid>/1","status":409}
{"action":"purge","target":"<uuid>","status":200}
{"action":"purge","target":"<uuid>","status":200}
{"action":"erase_party","target":"<uuid>/1","status":200}
```

## Run the erasure again after a restore

An old backup still has the agent's data, and it has no record of the erasure. If you restore it,
the data is back. `audit erasures-missing` finds such erasures in a copy of the log and does them
again. So keep a copy of the log outside the server. Make one now:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | sudo -u vcon tee /backup/vcon-server/erase-log.jsonl >/dev/null
```

Stop the server for the restore. Under systemd:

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

Put the backup in the place of the data directory
([back up and restore](@/docs/backup-and-restore.md#restore-the-data-directory) explains this):

```sh
sudo mv /var/lib/vcon-server /var/lib/vcon-server.erased
sudo cp -a "$BEFORE" /var/lib/vcon-server
```

Ask what is missing. This changes nothing. The agent is `present` again, and the exit code is 1:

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

`--apply` does the erasure again. The log does not say that the recording may go too, so say it
with `--erase-shared`:

```sh
sudo -u vcon vcon-server audit erasures-missing --tenant "$TENANT" \
  --log /backup/vcon-server/erase-log.jsonl --apply --erase-shared --config $CONFIG \
  | jq -c 'select(.action == "erase_party") | {index, applied}'
```

```text
{"index":1,"applied":true}
```

The log shows the second erasure. Its actor is `restore`:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -c --arg uuid "$UUID" '
      select(.actor == "restore")
      | select(.target == $uuid or .target == ($uuid + "/1"))
      | {action, status, fingerprint: (.fingerprint != null)}'
sudo rm -rf /var/lib/vcon-server.erased
```

```text
{"action":"purge","status":200,"fingerprint":false}
{"action":"purge","status":200,"fingerprint":false}
{"action":"erase_party","status":200,"fingerprint":true}
```

Each record holds a `fingerprint` of the erased person. It can be made only with the tenant's
key, and names nobody. The command compares it before it erases, so it never erases another
person who is now at that place. For a record without a fingerprint, read the vCon yourself, and
then give `--trust-index`.

## Complete the purge with a key rotation

**Do this once for many requests, not once for each.** It stops the server, and it ends all
backups from before. One rotation completes every erasure made since the last one. So erase each
person's parts when they ask, and rotate on a fixed day, for example once a month. Choose the
day so that the last step is done within the time that your law gives you to answer. Until then
the old backups still hold the data.

A backup holds the data as it was, sealed with the keys of that time. To make all old backups
unreadable, you replace both keys and destroy the old master key.

**After this, no backup from before can be restored. Make a new backup at the end.**
[Revoke and rotate keys](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key)
explains each step.

The server is still stopped, as these commands need it. `check` says that two destroyed versions
wait for a new tenant key:

```sh
sudo -u vcon vcon-server check --config $CONFIG \
  | jq -c 'select(.name == "acme") | {name, purges_awaiting_rotation}'
```

```text
{"name":"acme","purges_awaiting_rotation":2}
```

Replace the tenant key. The command prints nothing, and then no version waits:

```sh
sudo -u vcon vcon-server rekey tenant "$TENANT" --config $CONFIG
sudo -u vcon vcon-server check --config $CONFIG \
  | jq -c 'select(.name == "acme") | {name, purges_awaiting_rotation}'
```

```text
{"name":"acme","purges_awaiting_rotation":0}
```

Now the master key. **Do one step at a time. Go on only if it printed what this page shows.**
Only the last step destroys a key, and it refuses if a step before it failed. Make a new key
file:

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

Seal everything under the new key:

```sh
sudo -u vcon vcon-server rekey master --new-master "$NEW_MASTER" --config $CONFIG
```

```text
vcon-server: warning: no journal of sealed backups was read: <why, and what to look for>
{"master_key_id":"<new master key id>","next":"point master_key in the configuration at the new key file, start the server, then destroy every copy of the old master key"}
```

Name the new file in the configuration, and check that everything opens:

```sh
sudo test -s "$NEW_MASTER" && sudo sed -i "s|^master_key = .*|master_key = \"$NEW_MASTER\"|" $CONFIG
CHECKED=$(sudo -u vcon vcon-server check --config $CONFIG \
  | jq -c 'select(.name == null) | {problems}')
echo "$CHECKED"
```

```text
{"problems":0}
```

Back up the new master key and the data directory now, while the server is stopped: see
[back up and restore](@/docs/backup-and-restore.md). Then start the server. Under systemd:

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

Read the vCon again. Only `updated_at` differs, because the second erasure made a new version:

```bash
curl -sS "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER" -o rotated.vcon
cmp <(jq -c 'del(.updated_at)' rotated.vcon) <(jq -c 'del(.updated_at)' erased.vcon) && echo "the same vCon"
```

```text
the same vCon
```

Destroy the old master key. The command does it only if the configuration names the new key,
`check` found no problem, and the vCon is the same:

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

Then destroy every other copy of the old master key, those in backups too. From now on, no backup
from before the erasure can be read.

Two kinds of copies are left. Look for them:

- **A Parquet export** with the metadata level `full` holds names and numbers in clear. Find such
  exports by the `export` records of the tenant's log, and delete the files. See
  [exports](@/docs/export-parquet.md).
- **With the root key in OpenBao or Vault**, old backups open until you delete
  [the key of their time there](@/docs/openbao-transit.md#what-opens-an-old-backup).

## When a step fails

- **A `curl` error, or `401`, `403` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
  The erasure needs the `delete` scope; a key with `write` alone is
  refused `403`.
- **`428` [`precondition-required`](@/problems/precondition-required.md):**
  the request had no `If-Match`. Send the current version's tag, which a
  `GET` of the vCon answers in `ETag`.
- **`503` [`unavailable`](@/problems/unavailable.md) with `Retry-After`:** the
  tenant's [catalog](@/docs/glossary.md#catalog) was busy or, since 0.7.4, there was no room for the vCon.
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
  `--erase-shared`; a hold, a [signed vCon](@/docs/glossary.md#signed-vcon) or a vCon replaced after the
  backup is not erased.
- **`the master key is not the one server.sqlite was made under`:** after
  `rekey master`, the configuration still names the old key file. Point
  `master_key` at the new one.

## Clean up

Revoke the keys, and delete the files:

```sh
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label | startswith("erase-")) | select(.revoked_at == null) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $WRITER"
rm erase-1.vcon erase-2.vcon erase.headers erased.vcon rotated.vcon missing.jsonl
unset CURL_CA_BUNDLE
```

```text
401
```

## Next

- [Delete old vCons on a schedule](@/docs/retention-and-holds.md), so that fewer people have to ask.
- [Seal backups to a custodian](@/docs/sealed-backups.md).
