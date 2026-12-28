+++
title = "damaged"
template = "problem.html"
[extra]
status = 500
problem_title = "A stored version is damaged"
areas = ["read", "server"]
needs = "a server on which one byte in the file of a vCon was changed"
before = '''
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c24
curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
VERSION=$(curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $KEY" | jq -r '.[0].version')
OBJECT=$(sudo find "/var/lib/vcon-server/tenants/$TENANT/objects" -name "$VERSION")
sudo cp -p "$OBJECT" whole-object
printf 'changed' | sudo dd of="$OBJECT" bs=1 seek=40 conv=notrunc status=none
'''
after = '''
wait_for_it
sudo cp -p whole-object "$OBJECT"
curl -sS -f -o /dev/null "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY"
'''
+++

## What happened {#when}

The server found the [vCon](@/docs/glossary.md#vcon) in its database, and the file with the content is missing or
is no longer what the server wrote. It notices this because each file is encrypted
with a check of its own. It does not give out content that it cannot prove. Other
vCons are not concerned.

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c24" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 500,
  "title": "A stored version is damaged",
  "type": "https://vcon-server.com/problems/damaged"
}
```

## What to do {#what-to-do}

This is for the operator of the server.

1. Find out how many are damaged. The check needs the server to be stopped, and
   opens every stored version. `|| true` is there because it ends with status 1 when
   it finds something:

   ```sh
   sudo systemctl stop vcon-server
   { sudo -u vcon vcon-server check --config $CONFIG 2>/dev/null || true; } | jq -c 'select(.tenant) | {name, versions, damaged}'
   sudo systemctl start vcon-server
   ```

   ```text
   {"name":"acme","versions":<number>,"damaged":["<version id>"]}
   ```

2. Look for the reason before you repair, or it comes back: a failing disk, a copy that
   was not complete, a program that changed or removed files in the data directory.

   ```sh
   sudo journalctl -k -p err --since -7days -o cat | tail -n 20
   ```

   ```text
   …
   ```

3. Get the content back. The program that sent the vCon may still have it, or
   [a backup](@/docs/backup-and-restore.md#restore-the-data-directory) has the file.
   Files in the data directory have the version id as their name.

## How to see that it is repaired

`check` prints `"damaged":[]`, and the read gives `200`.

## Can I send the request again?

Yes, reading changes nothing. The answer stays the same until the file is repaired.
Each attempt is in the audit log.

## Related

- [Checking the data](@/docs/operations.md#checking-the-data)
- [Back up and restore](@/docs/backup-and-restore.md)
- [`internal`](@/problems/internal.md): the storage did not answer, and nothing is
  known about the content.
