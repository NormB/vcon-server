+++
title = "unauthorized"
template = "problem.html"
[extra]
status = 401
problem_title = "A valid bearer key is needed"
areas = ["access"]
+++

## What happened {#when}

The request came without a key, or with one that the server does not take: it is
incomplete, unknown or revoked. The server did nothing else with the request.

```sh
curl -sS "$URL/key" | jq .
```

```text
{
  "status": 401,
  "title": "A valid bearer key is needed",
  "type": "https://vcon-server.com/problems/unauthorized"
}
```

## Check these, in this order {#what-to-do}

### 1. The variable that holds the key is empty

This is the usual cause: a new shell, or the command that made the key failed. A
key has 64 characters:

```sh
echo "${#KEY}"
```

```text
64
```

If you see `0`, set the variable again.

### 2. The header is not written as it must be

The server wants the word `Bearer`, one space and the whole key. This request is
right, and shows what the key may do:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY" | jq -c .scopes
```

```text
["write","read","delete","legal","audit","tenant_admin"]
```

If your program is refused and this works, compare what the program sends.

### 3. The key was revoked, or it belongs to another server

The part of a key between the first two `_` is its id. The operator of the
server looks it up:

```sh
ID=$(echo "$KEY" | cut -d_ -f2)
sudo -u vcon vcon-server key list --config $CONFIG | jq -c --arg id "$ID" 'select(.id == $id) | {label, revoked_at}'
```

```text
{"label":"try-tenant","revoked_at":null}
```

`null` means that the key was not revoked. With a date there, or with no output
at all, this server will never take the key again. Make a new one:

```sh
NEW=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label new-reader --config $CONFIG | jq -r .token)
```

## How to see that it is repaired

`GET /key` answers `200` to every key that is good, and changes nothing:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $NEW"
```

```text
200
```

## Can I send the request again?

Yes, as soon as the key is right. Nothing was stored or changed. Each refused
attempt is counted in the audit log.

## Related

- [`key-expired`](@/problems/key-expired.md): the key was good until its last day.
- [`forbidden`](@/problems/forbidden.md): the key is good and may not do this.
- [Tenants and keys](@/docs/tenants-and-keys.md)
