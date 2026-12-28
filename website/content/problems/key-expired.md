+++
title = "key-expired"
template = "problem.html"
[extra]
status = 401
problem_title = "The key has expired"
areas = ["access"]
no_example = "The tests do not run the first example of this page, since the shortest life of a key is one day. Its answer was copied from a server whose clock was set two days ahead."
+++

## What happened {#when}

The key is a real one, and its last day is over. A key lives 90 days unless
another time was chosen when it was made. Nothing was read or changed.

<!-- docs-test: skip the shortest life of a key is one day -->
```sh
curl -sS "$URL/key" -H "Authorization: Bearer $OLD_KEY" | jq .
```

```json
{
  "status": 401,
  "title": "The key has expired",
  "type": "https://vcon-server.com/problems/key-expired"
}
```

## What to do {#what-to-do}

A key cannot be made to live longer. Make a new one with the same [scopes](@/docs/glossary.md#scope), give it
to the program that used the old one, and then revoke the old one.

1. See which keys end first. This is on the server:

   ```sh
   sudo -u vcon vcon-server key list --config $CONFIG \
     | jq -r 'select(.revoked_at == null and .expires_at != null) | "\(.expires_at) \(.id) \(.label) \(.scopes | join(","))"' | sort | head -n 1
   ```

   ```text
   <expiry> <id> <label> <scopes>
   ```

2. Make the new key. `--expires-days` takes 1 to 365:

   ```sh
   NEW=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label reports-2 \
     --expires-days 180 --config $CONFIG | jq -r .token)
   ```

   Without access to the server, a key with the scope `tenant_admin` can do the
   same with [`POST /tenant/keys`](@/docs/tenant-administration.md#set-a-key-s-expiry-and-see-when-it-was-last-used).
   An expired key cannot make its own replacement.

3. When the program uses the new key, revoke the old one. Its id is the part
   between the first two `_`:

   <!-- docs-test: skip OLD_KEY stands for the reader's expired key -->
   ```sh
   sudo -u vcon vcon-server key revoke "$(echo "$OLD_KEY" | cut -d_ -f2)" --config $CONFIG
   ```

To hear of it before the last day: the server writes a warning to its log every
day for each key that ends in the next 31 days, and counts them in the metric
`vcon_keys_expiring_soon`. See [key expiry](@/docs/operations.md#key-expiry).

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $NEW"
```

```text
200
```

## Can I send the request again?

Yes, with the new key. Nothing was stored while the old one was refused, so send
again what the program could not store since then.

## Related

- [`unauthorized`](@/problems/unauthorized.md): the answer for a key that is
  revoked, also when it has expired as well.
- [Replace a key without a gap](@/docs/rotate-keys.md#replace-a-key-without-a-gap)
