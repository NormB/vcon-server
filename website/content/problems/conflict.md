+++
title = "conflict"
template = "problem.html"
[extra]
status = 409
problem_title = "Another vCon holds the uuid"
areas = ["store"]
+++

## What happened {#when}

Your [tenant](@/docs/glossary.md#tenant) already has a [vCon](@/docs/glossary.md#vcon) with this uuid, and its content is not byte for byte
the one you sent. The stored one was not changed.

```sh
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c15
FIRST="{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
SECOND="{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": [{}]}"
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$FIRST"
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" -d "$SECOND" | jq .
```

```text
{
  "status": 409,
  "title": "Another vCon holds the uuid",
  "type": "https://vcon-server.com/problems/conflict"
}
```

## Check these, in this order {#what-to-do}

First see how the stored one differs from yours:

```sh
diff <(curl -sS "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | jq -S .) <(echo "$SECOND" | jq -S .) || true
```

```text
3c3,5
<   "parties": [],
---
>   "parties": [
>     {}
>   ],
```

### 1. There is no difference, or only in spaces and order

The program wrote the same vCon again in another form. It is stored already, and
there is nothing to do. Let the program keep the bytes that it sent first, and send
those: the same bytes get `200`.

### 2. It is a newer version of the same vCon

Replace the stored one with `PUT`. Name the version that you read, so that you do not
overwrite the change of somebody else:

```sh
ETAG=$(curl -sS -o /dev/null -D - "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" | tr -d '\r' | sed -n 's/^etag: //p')
curl -sS -o /dev/null -w '%{http_code}\n' -X PUT "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" \
  -H "If-Match: $ETAG" -H "Content-Type: application/vcon" -d "$SECOND"
```

```text
200
```

### 3. They are two different conversations

The program gave the same uuid to both. That is a fault in the program: each vCon
needs its own. [Make a version 8 uuid](@/docs/producers.md#make-a-version-8-uuid)
shows how, in several languages.

## Can I send the request again?

Yes, it does no harm. `POST` never overwrites anything.

## Related

- [`precondition-failed`](@/problems/precondition-failed.md): somebody else was
  faster with a `PUT`.
- [Storing vCons](@/docs/storing-vcons.md)
