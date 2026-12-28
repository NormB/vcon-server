+++
title = "under-hold"
template = "problem.html"
[extra]
status = 409
problem_title = "A vCon of the tenant is under a legal hold"
areas = ["erase", "admin"]
+++

## What happened {#when}

Somebody marked a [vCon](@/docs/glossary.md#vcon) with a legal hold: it must be kept, for example because of a
court case, and nothing of it may be erased. Your request would have erased
something. It was refused as a whole.

Two requests get this answer: erasing a party from a vCon that is held, and removing
a [tenant](@/docs/glossary.md#tenant) with `force=true` while any of its vCons is held.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1c
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": [{\"tel\": \"+15555550101\"}]}"
curl -sS -X PUT "$URL/legal/vcons/$UUID/hold" -H "Authorization: Bearer $KEY"
ETAG=$(curl -sS -o /dev/null -D - "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //p')
curl -sS "$URL/vcons/$UUID/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" \
  -H "Content-Type: application/json" -d '{"party": 0}' | jq .
```

```text
{
  "status": 409,
  "title": "A vCon of the tenant is under a legal hold",
  "type": "https://vcon-server.com/problems/under-hold"
}
```

## What to do {#what-to-do}

**Ask first.** Whoever set the hold had a reason, and to lift it can be against the
law. The audit log knows when it was set and with which key:

```sh
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $KEY" \
  | jq -r --arg uuid "$UUID" 'select(.target == $uuid and (.action | contains("hold"))) | "\(.at) \(.action) \(.actor)"'
```

```text
<time> hold <key id>
```

The last word is the id of the key. `vcon-server key list` shows to whom it was
given.

If the hold may end, a key with the [scope](@/docs/glossary.md#scope) `legal` lifts it. Then the request works:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/legal/vcons/$UUID/hold" -H "Authorization: Bearer $KEY"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID/erase-party" -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" \
  -H "Content-Type: application/json" -d '{"party": 0}'
```

```text
204
200
```

A tenant with held vCons can be removed only on the server itself, with the server
stopped. See [`tenant remove`](@/docs/command-line.md).

## Can I send the request again?

Yes. As long as the hold is there, the answer stays the same and nothing is erased.

## Related

- [Legal holds](@/docs/retention-and-holds.md#legal-holds)
- [Erase a party's data](@/docs/erase-party.md)
