+++
title = "Send vCons from a program"
description = "A short script that sends every vCon in a folder, tries again after an error, and sets a refused one aside with the reason. Then the rules behind it, for a program of your own."
weight = 14

[extra]
group = "how-to"
recording_law = true
+++

A program that makes [vCons](@/docs/glossary.md#vcon) and sends them to the server is
called a producer: a call recorder, a telephone system, a script of your own. This page
gives you a script that does it for a folder, and the rules to follow if you write your own.

You may not need a script:

- **You have files and want to send them once:** use
  [`vcon-client store`](@/docs/vcon-client.md).
- **You want the calls of a SIP network:** [sipnab](@/docs/sipnab.md) listens to
  them and sends each one, with its sound when it can hear it.
- **You are looking for the vCon [Conserver](@/docs/glossary.md#conserver):** that is
  another project, at
  [github.com/vcon-dev/vcon-server](https://github.com/vcon-dev/vcon-server).

## Before you start

You need the server from [getting started](@/docs/getting-started.md), and `bash`, `curl`
and `jq` where the script runs. On another machine than the server, copy `ca.pem` there
first.

Each producer gets a key of its own that may only store. On the server, make one and put
it into a file that only you can read:

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
TOKEN=$(sudo -u vcon vcon-server key create --tenant "$TENANT" \
  --scope write --label recorder-east-1 --config $CONFIG | jq -r .token)
(umask 077; echo "Authorization: Bearer $TOKEN" > recorder.auth)
wc -c recorder.auth
```

```text
87 recorder.auth
```

The file holds the whole header, so the key never stands on a command line, where other
users of the machine could see it. The key ends after 90 days: see
[key expiry](@/docs/operations.md#key-expiry).

## Write the script

This makes the file `send-vcons.sh`:

```sh
cat > send-vcons.sh <<'END'
#!/bin/bash
# Sends every vCon in outbox/ to vcon-server. A stored one moves to sent/,
# a refused one to refused/, with the reason beside it.
URL=${URL:-https://vcon.example.com:8443}
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
mkdir -p outbox sent refused

for file in outbox/*.vcon; do
  [ -e "$file" ] || continue
  name=$(basename "$file")
  status=$(curl -sS -o answer.json -w '%{http_code}' "$URL/vcons" \
    --retry 3 --retry-connrefused --max-time 60 \
    -H @recorder.auth -H "Content-Type: application/vcon" \
    --data-binary "@$file")
  case $status in
    200 | 201)
      mv "$file" sent/
      echo "$name: stored" ;;
    409 | 410 | 413 | 415 | 422)
      mv "$file" refused/
      mv answer.json "refused/$name.why"
      echo "$name: refused, $status" ;;
    *)
      echo "$name: kept for later, $status"
      exit 1 ;;
  esac
done
END
chmod +x send-vcons.sh
```

It sorts the answers into three kinds:

- **Stored:** `200` or `201`. Done.
- **This vCon is refused:** sending it again cannot help. It is set aside, and the others
  go on.
- **Everything else:** the server is busy, is not there, or does not take the key. That
  is no fault of the vCon, so it stays in `outbox`. `curl --retry` has already tried
  again, with a longer wait each time, or as long as the server asked in `Retry-After`.

## Try it

Put two vCons into `outbox`. The second lacks `created_at`, which every vCon must have:

```sh
mkdir -p outbox
cat > outbox/call-1.vcon <<'EOF'
{"vcon": "0.5.0", "uuid": "01a2b7f1-e2c0-8b14-bb82-041452eb905f", "created_at": "2026-12-27T14:40:12Z", "parties": [{"tel": "+15555550101"}]}
EOF
cat > outbox/call-2.vcon <<'EOF'
{"vcon": "0.5.0", "uuid": "01a2b7f1-e2c0-8b15-bb82-041452eb905f", "parties": [{"tel": "+15555550102"}]}
EOF
```

First see what happens when the server is not there. Nothing listens on port 8444:

<!-- docs-test: exit 1 -->
```sh
URL=https://vcon.example.com:8444 ./send-vcons.sh 2>/dev/null
```

```text
call-1.vcon: kept for later, 000
```

It tried four times in seven seconds, and lost nothing. Now with the right address:

```sh
./send-vcons.sh
ls sent refused
```

```text
call-1.vcon: stored
call-2.vcon: refused, 422
refused:
call-2.vcon
call-2.vcon.why

sent:
call-1.vcon
```

The reason is beside the refused one:

```sh
jq . refused/call-2.vcon.why
```

```text
{
  "status": 422,
  "title": "The vCon has no created_at",
  "type": "https://vcon-server.com/problems/missing-created-at"
}
```

`type` is the address of the page about this fault. Correct the file, move it back to
`outbox`, and run the script again.

To run it every minute, add a line to the crontab of the account, with the folder where the
script is: `* * * * * cd /srv/recorder && flock -n .lock ./send-vcons.sh`. `flock` stops a
second run from starting while the first still works.

## What each answer means

| Answer | What happened | What to do |
|---|---|---|
| `201` | Stored | Done |
| `200` | The same bytes were stored before | Done |
| `409` [`conflict`](@/problems/conflict.md) | Another vCon has this uuid | Do not repeat. Two vCons share a uuid, or this one changed and has to be [replaced](#updating-a-vcon) |
| `410` [`gone`](@/problems/gone.md) | The vCon with this uuid was deleted | Do not repeat |
| `413` [`too-large`](@/problems/too-large.md) | The vCon is too large | Do not repeat. [Keep the recording outside the vCon](#keep-recordings-by-url) |
| `415` [`unsupported-media-type`](@/problems/unsupported-media-type.md) | The `Content-Type` is wrong | Do not repeat. Correct the program |
| `422` | The file breaks a rule of the format | Do not repeat. Correct the program |
| `401` [`unauthorized`](@/problems/unauthorized.md), [`key-expired`](@/problems/key-expired.md), `403` [`forbidden`](@/problems/forbidden.md) | The key is wrong, too old, or may not store | Stop, and give the producer a new key |
| `507` [`quota-exceeded`](@/problems/quota-exceeded.md), [`directory-full`](@/problems/directory-full.md) | No room is left for this tenant | Stop. The operator has to act |
| `429` [`rate-limited`](@/problems/rate-limited.md) | Too many requests | Wait as long as `Retry-After` says, then repeat |
| `408` [`timeout`](@/problems/timeout.md), `500` [`internal`](@/problems/internal.md), `503` [`unavailable`](@/problems/unavailable.md), or no answer | Something is slow or down | Repeat, and wait longer each time |

**A repeat is always safe.** If the first try was stored after all, the same bytes answer
`200`, and nothing is stored twice. So if you did not see an answer, send it again.

In a program of your own, wait 1, 2, 4, 8 seconds and so on up to a few minutes, and
add a little random time, so that many producers do not come back at the same moment.

## Make a version 8 uuid

The program that makes a vCon chooses its uuid. The format asks for version 8: the time
in milliseconds, 12 random bits, and a part made from the name of the machine. In Python:

```python
import hashlib, secrets, time, uuid

def uuid_v8(host="recorder.example.com"):
    ms = time.time_ns() // 1_000_000
    rand_b = int.from_bytes(hashlib.sha1(host.encode()).digest()[:8], "big") >> 2
    value = (ms << 80) | (0x8 << 76) | (secrets.randbits(12) << 64) | (0b10 << 62) | rand_b
    return str(uuid.UUID(int=value))
```

- A uuid of another version is stored too, with the warning `4.1.2-should-v8`.
- If you make many in one millisecond, wait for the next one. The
  [client examples](@/docs/clients.md) in curl, Python, TypeScript, Go and Rust do so. For
  `bash` there is [a shorter function](@/docs/first-vcon.md#write-a-vcon).
- The uuid shows when the call took place, and it stays in the
  [audit log](@/docs/glossary.md#audit-log) after the vCon is erased. If nobody may learn the
  time, [use a random one](@/docs/audit-logs.md#a-uuid-can-hold-the-time-of-a-call).

## Read the warnings

A vCon that leaves out an advice of the format is stored, and the answer lists what it
left out:

```json
{"warnings":[{"detail":"validation SHOULD be provided when name is.","draft":"draft-ietf-vcon-vcon-core-05","pointer":"/parties/0/validation","rule":"4.4.7-should-validation"}]}
```

Write them to the log of your program, and correct the program when you have time.
Nothing is lost if you do not. A vCon with nothing to say about has an answer without a
body. [Storing vCons](@/docs/storing-vcons.md#warnings) lists the warnings.

## Keep recordings by URL

A recording can be inside the vCon, as text in base64url, or outside, with its address and
a checksum in the vCon. Inside is simpler. It needs about 43 kB for each second of an 8 kHz
stereo WAV file, so a request of 16 MiB, the most that the server takes by default, holds
about six and a half minutes. For longer calls, put the recording into file storage and
send its address.

## Updating a vCon

When a transcript or a summary is ready after the call, replace the vCon: send the whole
new one with `PUT /vcons/{uuid}`. The header `If-Match` says which version you have changed.
It is the `ETag` of the answer when you stored it:

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
ETAG=$(curl -sS -o /dev/null -D - "$URL/vcons" -H @recorder.auth \
  -H "Content-Type: application/vcon" --data-binary @sent/call-1.vcon \
  | sed -n 's/^etag: \(.*\)\r$/\1/p')
echo "$ETAG"
jq -c '.subject = "An order"' sent/call-1.vcon > new.vcon
curl -sS -o /dev/null -w '%{http_code}\n' -X PUT \
  "$URL/vcons/01a2b7f1-e2c0-8b14-bb82-041452eb905f" -H @recorder.auth \
  -H "Content-Type: application/vcon" -H "If-Match: $ETAG" --data-binary @new.vcon
unset CURL_CA_BUNDLE
```

```text
"<version>"
200
```

The first request only asks for the `ETag`: it sends the stored bytes again, which changes
nothing. A program keeps the `ETag` from its first answer.

A `412` means that somebody else changed it first. Read the vCon as it is now, which needs a
key that may read, put your change into it, and send it with its `ETag`.

A signed or encrypted vCon cannot be replaced. Send a new one, with a new uuid.

## When a step fails

- **`kept for later, 000`:** the server did not answer. Run the script without `2>/dev/null`
  to see what `curl` says, then see
  [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`kept for later, 401`:** `recorder.auth` holds no key or an old one.
- **`kept for later, 403`:** the key may not store. It needs the
  [scope](@/docs/glossary.md#scope) `write`.
- **Any other error:** `answer.json` has the answer of the server, and its `type` is the
  address of a page that says what to do.

## Next

- [Client examples](@/docs/clients.md): whole programs in five languages.
- [Use keys and scopes](@/docs/keys-and-scopes.md): keys for the programs that read.
- [The HTTP API](@/docs/http-api.md): every route.
