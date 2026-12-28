+++
title = "Read the audit logs"
description = "Find out who stored, read, changed or deleted a vCon, copy a tenant's audit log over HTTPS, and prove that nobody changed it."
weight = 36

[extra]
group = "how-to"
+++

Who read this vCon? The [audit log](@/docs/glossary.md#audit-log) answers. The server writes a record for each request
that reads or changes data, also for each one it refuses. The answer looks like this: a key
stored the vCon, read it, and then looked at the names in it.

```text
{"at":"…","action":"create","status":201,"actor":"b27…"}
{"at":"…","action":"read","status":200,"actor":"b27…"}
{"at":"…","action":"reveal_parties","status":200,"actor":"b27…"}
```

Each [tenant](@/docs/glossary.md#tenant) has a log of its own, and the server has one more, the admin log, for its
own management. This page reads both. [Audit logs](@/docs/audit-logs.md) explains what is
recorded and [what is not](@/docs/audit-logs.md#what-is-not-recorded), and
[audit log records](@/docs/audit-log-records.md) lists every action.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

Reading a log changes nothing.

## Make a key that may read the log

The first key reads the log. It needs the [scope](@/docs/glossary.md#scope) `audit`. The second one stores and reads
a vCon, so that there is something to find. Keep the id of each key: the log names a key by its
id.

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
CREATED=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope audit \
  --label audit-reader --config $CONFIG)
AUDITOR=$(echo "$CREATED" | jq -r .token)
AUDITOR_ID=$(echo "$CREATED" | jq -r .id)
CREATED=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read \
  --label audit-worker --config $CONFIG)
WORKER=$(echo "$CREATED" | jq -r .token)
WORKER_ID=$(echo "$CREATED" | jq -r .id)
unset CREATED
```

## Make records to find

Store a vCon with the second key, and read it. Then read it again with `reveal=parties`. A
program that shows a vCon to a person sends this to say which part the person looked at. The first line makes a new uuid for this page:

```sh
UUID=01a2b7e8-ac01-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
cat > audit.vcon <<EOF
{"vcon": "0.5.0", "uuid": "$UUID",
 "created_at": "2026-10-27T12:00:00Z", "parties": [{"tel": "+15555550101"}]}
EOF
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $WORKER" -H "Content-Type: application/vcon" \
  --data-binary @audit.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $WORKER"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID?reveal=parties" \
  -H "Authorization: Bearer $WORKER"
```

```text
201
200
200
```

## Who read this vCon? {#export-a-log-on-the-host}

On the server's host, `audit export` writes the whole log of a tenant, oldest first, one JSON
object a line. Pick the lines of one vCon:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -c --arg uuid "$UUID" 'select(.target == $uuid) | {at, action, status, actor}'
```

```text
{"at":"<time>","action":"create","status":201,"actor":"<key id>"}
{"at":"<time>","action":"read","status":200,"actor":"<key id>"}
{"at":"<time>","action":"reveal_parties","status":200,"actor":"<key id>"}
```

`actor` is the id of the key. Its label says who holds it. This is why each program and each
person needs [a key of its own](@/docs/keys-and-scopes.md):

```sh
sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -r --arg id "$WORKER_ID" 'select(.id == $id) | .label'
```

```text
audit-worker
```

A whole record has more members. None of them holds text of the vCon or a key:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -c --arg uuid "$UUID" 'select(.target == $uuid and .action == "create")'
```

```text
{"action":"create","actor":"<key id>","at":"<time>","closes":null,"count":1,"counted":false,"leaf":"<leaf>","n":<n>,"seq":<seq>,"status":201,"target":"<uuid>","version":"<version>"}
```

[Audit log records](@/docs/audit-log-records.md) describes each member.

`--since <seq>` writes only the records after that one. Keep the last `seq` you read, and give
it the next time. Here nothing is new:

```sh
LAST=$(sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG \
  | jq -s '.[-1].seq')
sudo -u vcon vcon-server audit export --tenant "$TENANT" --since "$LAST" --config $CONFIG \
  | jq -s length
```

```text
0
```

`--admin` writes the admin log. It shows who made the first key. The actor `cli` is a command on
the host:

```sh
sudo -u vcon vcon-server audit export --admin --config $CONFIG \
  | jq -c --arg id "$AUDITOR_ID" 'select(.target == $id) | {action, actor, status}'
```

```text
{"action":"key_create","actor":"cli","status":201}
```

## Read a log over HTTPS

An auditor needs no account on the server. `GET /audit` answers the same lines to a key with
`audit`:

```sh
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $AUDITOR" \
  | jq -c --arg uuid "$UUID" 'select(.target == $uuid) | {action, status}'
```

```text
{"action":"create","status":201}
{"action":"read","status":200}
{"action":"reveal_parties","status":200}
```

One answer holds 1000 records, or as many as `limit` says, up to 10000. To copy a longer log,
ask for the records after the last `seq` you have, until an answer is shorter:

```sh
after=0
: > audit.jsonl
while :; do
  page=$(curl -sS "$URL/audit?after=$after" -H "Authorization: Bearer $AUDITOR")
  [ -n "$page" ] || break
  printf '%s\n' "$page" >> audit.jsonl
  [ "$(printf '%s\n' "$page" | wc -l)" -lt 1000 ] && break
  after=$(printf '%s\n' "$page" | tail -n 1 | jq .seq)
done
jq -c --arg uuid "$UUID" 'select(.target == $uuid) | .action' audit.jsonl
```

```text
"create"
"read"
"reveal_parties"
```

Reading the log over HTTPS is recorded too:

```sh
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $AUDITOR" \
  | jq -c --arg id "$AUDITOR_ID" 'select(.actor == $id) | {action, status}' | sort -u
```

```text
{"action":"audit_read","status":200}
```

A key without the `audit` scope is refused with `403`, and an [operator key](@/docs/glossary.md#operator-key)
reads the admin log at `GET /admin/audit` in the same way:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/audit" -H "Authorization: Bearer $WORKER"
```

```text
403
```

## See who revealed what

The [console](@/docs/console.md) hides names and content first. When a person asks for a part,
the console says so to the server, and the log has a [reveal](@/docs/audit-logs.md#reveals).
List the reveals of one vCon:

```sh
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $AUDITOR" \
  | jq -r --arg uuid "$UUID" '
      select(.target == $uuid and (.action | test("^(legal_)?reveal_")))
      | "\(.action) \(.status) \(.actor)"'
```

```text
reveal_parties 200 <key id>
```

`action` ends with the part that was shown, and the last column is the id of the key. If the
answer has 10,000 lines, go on with `after=<seq>`, as above.

## Verify an audit log

Can you trust the log? Somebody with access to the server's disk could change it. So each record
is part of a hash tree, and the server signs the state of that tree about once a minute. Such a
signature is a [checkpoint](@/docs/glossary.md#checkpoint). `audit verify` checks every record against
the checkpoints, and names the first one that does not fit.

An auditor keeps a copy of the checkpoints and of the public keys outside the server. This gets
both, and waits for the first checkpoint:

```sh
for _ in $(seq 60); do
  curl -sS "$URL/audit/checkpoints" -H "Authorization: Bearer $AUDITOR" > checkpoints.jsonl
  [ -s checkpoints.jsonl ] && break
  sleep 5
done
curl -sS "$URL/audit/checkpoint-keys" -H "Authorization: Bearer $AUDITOR" > keys.jsonl
jq -c '{alg}' keys.jsonl
```

```text
{"alg":"ed25519"}
```

Check the log on the host. `break` is `null`: nothing was changed. The report also has
`verified_to`, the last place that a checkpoint covers, and `unsigned_tail`, the number of
records after it:

```sh
sudo -u vcon vcon-server audit verify --tenant "$TENANT" --config $CONFIG \
  | jq -c '{signed: (.checkpoints > 0), break}'
```

```text
{"signed":true,"break":null}
```

The auditor can check a copy on another machine, without the server's data or keys. Take the
export after the copy of the checkpoints, so that it has every record they cover. `--witness`
names checkpoints that you kept from an earlier time. It finds a log that somebody wrote and
signed again with the server's own key:

```sh
sudo -u vcon vcon-server audit export --tenant "$TENANT" --config $CONFIG > copy.jsonl
vcon-server audit verify --tenant "$TENANT" --log copy.jsonl \
  --checkpoints checkpoints.jsonl --keys keys.jsonl --witness checkpoints.jsonl \
  | jq -c '{signed: (.checkpoints > 0), break}'
```

```text
{"signed":true,"break":null}
```

Now change one record of the copy. The check finds it:

```sh
jq -c 'if .n == 1 then .status = 500 else . end' copy.jsonl > changed.jsonl
vcon-server audit verify --tenant "$TENANT" --log changed.jsonl \
  --checkpoints checkpoints.jsonl --keys keys.jsonl > report.json || echo "exit $?"
jq -c '.break | {kind, n}' report.json
```

```text
vcon-server: the audit log breaks at place 1, record <seq>: leaf; see its report
exit 1
{"kind":"leaf","n":1}
```

`kind` says how the log breaks:

| `kind` | What it means |
|---|---|
| `leaf` | the record's members do not give its stored `leaf`: the record was changed |
| `gap` | a place is missing or repeated: a record was removed, added or moved |
| `order` | a `seq` does not rise with the place |
| `root` | a checkpoint's root is not the root of the records it covers: a record was changed with its leaf made again |
| `prev` | a checkpoint does not name the checkpoint before it: a checkpoint was removed |
| `signature` | a checkpoint's signature does not verify |
| `untrusted-key` | a checkpoint is signed by a key the log did not publish, one `--trusted-key` does not name, one older than the key that signed the checkpoint before it, or one whose `key_id` is not its own |
| `wrong-log` | a checkpoint is of another log |
| `truncated` | a checkpoint covers records the log no longer holds |
| `witness-ahead` | a kept copy covers records the log no longer holds |
| `witness-differs` | a kept copy's root is not the log's root at its place |
| `count` | a counted record's `count` is not the count the record that closes it holds |
| `legacy` | the records from before the hash tree are not the ones the checkpoints count |

`n` is the place of the record, or of the checkpoint, that breaks, and
`seq` that record's `seq` when the log holds one there. A `clock-back`
warning names a record whose time is more than five minutes before the one
before it, as two servers' clocks can be; it does not break the log.
`--trusted-key <hex>`, the `public` of a key line, of Ed25519 or ML-DSA, may be given more than
once: then a checkpoint signed by any other key breaks the log.

`signed_by` (since 0.7.0) is the `key_id` and the `alg` of the key that signed
the last checkpoint. That signature covers every record up to `verified_to`.
Compare it with the key you expect: a copy of the key's line, taken when the
log began to use it and kept outside the server. After a change to ML-DSA it
must name the ML-DSA key (see
[the signature of a checkpoint](@/docs/audit-logs.md#the-signature-of-a-checkpoint)).

## When a step fails

- **A `curl` error, or `401` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`403` from `/audit`:** the key has no `audit` scope. `GET /key` with
  that key shows its scopes.
- **`400`, [`bad-query`](@/problems/bad-query.md), from `/audit`:** a
  parameter the route does not take, one given twice, `limit` outside 1 to
  10000, or `after` that is not a number.
- **A reveal shows as `read`:** the client read without `reveal`. A console page that was open
  while the server was upgraded does this: reload the page.
- **A reveal's line has status `410` or `404` and no version:** the reveal
  was refused. The vCon was deleted or was never stored, and the record
  shows what was asked for.
- **A read with `?reveal=` answers `400`,
  [`bad-query`](@/problems/bad-query.md):** the marker was not the only
  parameter, was given twice or names no part. The refusal is recorded as a
  `read` (or `legal_read`) with status 400, and no vCon is sent.
- **`audit export` stops with `the output could not be written: Broken pipe`:**
  the command it was piped to, such as `head`, stopped reading. The log is
  unchanged.
- **`checkpoints.jsonl` stays empty:** the server has not yet made a
  checkpoint of the log; it makes one `audit.checkpoint_interval` after it
  starts (60 seconds unless configured) and then each interval in which
  the log has new records.
- **`audit verify --log` breaks as `truncated` on an export you did not
  change:** the export was taken before the copy of the checkpoints, so
  they cover records it does not hold. Export again.

## Clean up

Delete the files, and revoke the two keys:

```sh
rm audit.vcon audit.jsonl checkpoints.jsonl keys.jsonl copy.jsonl changed.jsonl report.json
sudo -u vcon vcon-server key revoke "$AUDITOR_ID" --config $CONFIG
sudo -u vcon vcon-server key revoke "$WORKER_ID" --config $CONFIG
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/audit" -H "Authorization: Bearer $AUDITOR"
unset CURL_CA_BUNDLE
```

```text
401
```

## Next

- [Erase one person's data](@/docs/erase-party.md), and see the record of it.
- [Checkpoints and signing keys](@/docs/http-api.md#checkpoints-and-signing-keys): what each line
  holds, and the same for the admin log.
