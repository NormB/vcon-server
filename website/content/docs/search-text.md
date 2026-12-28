+++
title = "Search vCon text"
description = "Find the vCons in which a word was said: turn search on, search a time window over HTTPS or MCP, go on where an answer stopped, and see what a search costs."
weight = 40

[extra]
group = "how-to"
+++

Which calls of this week were about a refund? A search finds the [vCons](@/docs/glossary.md#vcon) of one
[tenant](@/docs/glossary.md#tenant) that hold a word. You name the word and the start of a time window:

```json
{"text": "refund", "since": "2026-12-21T00:00:00Z"}
```

The answer names each vCon that has the word, and the part it is in. This one has it once in a
dialog:

```json
{"uuids": ["01a07da8-c2bb-83e5-b9a2-279e0d16bc90"], "parts": {"dialog": 1}}
```

It never holds the text itself. You read the vCon next, and the audit log shows that read as any
other.

**What it costs.** The server keeps no index, because an index would hold the words of the
vCons in a second place. It opens each vCon of the window, one after the other. So a search is
right for a question now and then, over days or weeks, and wrong for a search box that many
people use. One call looks at 1000 vCons at most, unless you [change the limit](#limits).

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

Turning search on restarts the server. Requests fail for the few seconds this takes.

## Turn search on

Search is off at the start. While it is off, `POST /vcons/search` answers `404`.

1. Make a key that stores and reads vCons:

   ```sh
   URL=https://vcon.example.com:8443
   export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
   CONFIG=/etc/vcon-server/vcon-server.toml
   TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
     | jq -r 'select(.name == "acme") | .id')
   KEY=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --scope write \
     --label search --config $CONFIG | jq -r .token)
   ```

2. Add the `[search]` table at the end of the configuration:

   ```sh
   printf '\n[search]\nenabled = true\n' | sudo tee -a $CONFIG >/dev/null
   ```

3. Restart the server. Under systemd:

   <!-- docs-test: only systemd -->
   ```sh
   sudo systemctl restart vcon-server
   timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
   ```

   ```text
   answering
   ```

   Or, without systemd, stop it and start it again:

   <!-- docs-test: only no-systemd -->
   ```sh
   sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
   ```

   ```text
   {"pid":<pid>,"stopped":true}
   ```

   <!-- docs-test: only no-systemd; background serving -->
   ```sh
   sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
   ```

   ```text
   <time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
   …
   ```

## Search

1. Store a vCon in which somebody says `refund`. `SINCE` is the start of the window. The
   `sleep` makes sure that only this vCon is in it:

   ```sh
   sleep 1
   SINCE=$(date -u +%Y-%m-%dT%H:%M:%SZ)
   cat > refund.vcon <<'END'
   {
     "vcon": "0.5.0",
     "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc90",
     "created_at": "2026-11-24T12:00:00Z",
     "subject": "Billing call",
     "parties": [{"mailto": "agent@example.com"}],
     "sessions": [{"start": "2026-11-24T12:00:00Z", "parties": [0], "dialog": [0]}],
     "dialog": [
       {"type": "text", "start": "2026-11-24T12:00:00Z", "parties": [0],
        "mediatype": "text/plain", "encoding": "none", "body": "The refund was sent today."}
     ]
   }
   END
   curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
     -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
     --data-binary @refund.vcon
   ```

   ```text
   201
   ```

2. Search from `SINCE` to now:

   ```sh
   curl -sS -X POST "$URL/vcons/search" -H "Authorization: Bearer $KEY" \
     -H 'Content-Type: application/json' \
     --data "{\"text\": \"refund\", \"since\": \"$SINCE\"}" \
     | jq -c '{uuids: [.hits[].uuid], parts: .hits[0].parts, scanned, stopped}'
   ```

   ```text
   {"uuids":["01a07da8-c2bb-83e5-b9a2-279e0d16bc90"],"parts":{"dialog":1},"scanned":1,"stopped":"end"}
   ```

   `scanned` counts the vCons it opened. `stopped` is `end`: it reached the end of the window.

3. Read what was said. `reveal=dialog` says in the audit log that you looked at the dialog:

   ```sh
   curl -sS "$URL/vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc90?reveal=dialog" \
     -H "Authorization: Bearer $KEY" | jq -r '.dialog[0].body'
   ```

   ```text
   The refund was sent today.
   ```

### Go on where an answer stopped

If `stopped` is `scan`, `hits`, `bytes` or `time`, the answer stopped before the end of the
window. It then has a member `next`. Send the same request again, with `cursor` set to that
value.

### The fields of a request


| Field | Meaning | Default |
|---|---|---|
| `text` | What to find, 1 to 256 characters | required |
| `match` | `substring`, or `regex` for a regular expression (linear time) | `substring` |
| `case` | `insensitive` or `sensitive` | `insensitive` |
| `parts` | Any of `parties`, `subject`, `dialog`, `analysis` | all four |
| `since` | Start of the window, RFC 3339, by first stored time, included | required |
| `until` | End of the window, RFC 3339, not included | now, by the catalog's clock |
| `scan` | vCons to scan in this call, 1 to `search.max_scan` | `search.max_scan` |
| `hits` | Hits to answer in this call, 1 to `search.max_hits` | `search.max_hits` |
| `cursor` | The `next` of an earlier answer, to go on | none |

The catalog's clock is this server's own clock. With a
[PostgreSQL catalog](@/docs/postgres-catalog.md) it is the clock of the database server.

A tenant that [requires consent](@/docs/http-api.md#reading-under-consent)
needs the header `Purpose` with a search, since 0.7.3. Only vCons whose [consent
record](@/docs/glossary.md#consent-record) lists that purpose with the scope `full` are searched, and `scanned`
counts no other.

## Search over MCP

The MCP tool `vcon_search` takes the same fields as its arguments and
answers the same object. [Connect an AI agent](@/docs/connect-mcp.md) shows how to call a tool.

The tool's answer is held to `mcp.response_bytes` (1 MiB by default): it
answers at most as many hits as fit at their longest, 278 bytes each after
302 bytes for the rest of the answer, and stops with `stopped: "bytes"` and
`next` when its `unreadable` uuids would pass the budget. With search on, the
server does not start with `mcp.response_bytes` under 580 bytes.

## See it in the audit log {#verify}

The tenant's audit log has one record `search` for each search, with its window, and one
`search_hit` for each vCon found. The word you searched for is in no record:

```sh
AUDIT=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope audit \
  --label search-audit --config $CONFIG | jq -r .token)
curl -sS "$URL/audit" -H "Authorization: Bearer $AUDIT" \
  | jq -c 'select(.action == "search" or .action == "search_hit") | {action, status}'
```

```text
{"action":"search_hit","status":200}
{"action":"search","status":200}
```

## What is matched

- Parties: `name`, `tel`, `mailto`, `sip` and `did`.
- The subject.
- Dialog and analysis bodies held in the vCon: text as it is; a body of
  encoding `json`, its string values (never its keys); a `base64url` body
  only when its media type is `text/*` or `application/json`.
- A [signed vCon](@/docs/glossary.md#signed-vcon)'s payload.

Never matched: content held at a `url` (a search makes no request), audio,
video and images, attachments, extensions, a reference to another vCon
(`redacted`, `appended`, `amended`, `redacted_from`, `amended_from`),
deleted and older versions, and an encrypted ([JWE](@/docs/glossary.md#encrypted-vcon)) vCon, which is counted
in `skipped.encrypted`.

A string can hold a mark such as `__REDACTED_REF_1` in the place of words that were taken out.
If `redacted_strings` has an entry for it, the mark is not text of the conversation. A search
passes over the mark, over the entry's `type` and over the `orig` it may keep, and matches the
text before and after it apart. A mark without an entry is matched as text.

Case-insensitive matching lowers both sides (Unicode lower case, not full
case folding: `ß` does not match `SS`). A regular expression's `case:
insensitive` is ASCII only.

## Limits

| Key | Meaning | Default | Most |
|---|---|---|---|
| `search.max_window_days` | Longest window, in days | `31` | `366` |
| `search.max_scan` | vCons one call scans | `1000` | `10000` |
| `search.max_hits` | Hits one call answers | `100` | `1000` |
| `search.max_bytes` | Decrypted bytes one call reads | `268435456` | `1073741824` |
| `search.max_vcon_bytes` | Largest vCon a search reads, inflated; larger ones are counted in `skipped.too_large`, and since 0.7.4 so is one stored before that is past the [fixed limit](@/docs/configuration.md#fixed-limits) on its values | `16777216` | `limits.inflated`, at most `1073741824` |
| `search.max_seconds` | Longest one call runs | `5` | `30` |
| `search.per_key_per_minute` | Searches one key may make in a minute | `6` | `600` |
| `search.per_tenant_per_minute` | Searches one tenant's keys may make in a minute | `30` | `6000` |
| `search.concurrent` | Searches running at once on the server; a tenant runs one | `2` | the host's cores, at most 1024 |

A search holds one vCon in memory at a time. It needs about three times the size of that vCon:
measured, a vCon of 16 MiB took 48 MiB more. On a host with little memory, lower
`search.max_vcon_bytes`.

## When a step fails

- **`404` from `POST /vcons/search`:** search is off. Check the `[search]`
  table and restart.
- **`400`, [`bad-query`](@/problems/bad-query.md):** a field is missing or
  out of range: no `since`, a window longer than `search.max_window_days`,
  `until` not after `since`, a text empty or over 256 characters, a regular
  expression that does not compile or is too large, or an unknown field.
- **`429`, [`search-limited`](@/problems/search-limited.md):** the key or the
  tenant made its searches for this minute. Wait the `Retry-After` seconds.
- **`503`, [`search-busy`](@/problems/search-busy.md):** a search of the same
  tenant, or `search.concurrent` searches, are running.
- **`stopped` is `time` with objects in S3:** each vCon is one request to the
  bucket. Narrow the window, or follow `next`.
- **A uuid in `unreadable`:** that vCon's object did not open. Run
  `vcon-server check` (see [operations](@/docs/operations.md)).

## Clean up

Revoke the two keys, and delete the file. Search stays on. To turn it off, take the `[search]`
table out of the configuration and restart the server:

```sh
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label == "search" or .label == "search-audit") | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
rm refund.vcon
unset CURL_CA_BUNDLE
```

## Next

- [Let an AI agent search](@/docs/connect-mcp.md).
- [See who read what](@/docs/read-audit-logs.md).
- For many questions over all vCons, [export them to Parquet](@/docs/export-parquet.md).
