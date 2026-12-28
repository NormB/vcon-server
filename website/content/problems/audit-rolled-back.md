+++
title = "audit-rolled-back"
template = "problem.html"
[extra]
status = 503
problem_title = "The tenant's audit log is behind the server checkpoint"
areas = ["server"]
needs = "a server on which the database of one tenant was replaced by an older copy. The newest one is still in <code>/var/backups/acme-newest</code>"
before = '''
HOME_OF_ACME=/var/lib/vcon-server/tenants/$TENANT
sudo systemctl stop vcon-server
sudo mkdir -p /var/backups/acme-older /var/backups/acme-newest
sudo cp -p "$HOME_OF_ACME"/catalog.sqlite* /var/backups/acme-older/
try_with '\n[audit]\ncheckpoint_interval = 1\n'
curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c25", "created_at": "2026-12-27T12:00:00Z", "parties": []}'
sleep 5
sudo systemctl stop vcon-server
sudo sh -c "mv $HOME_OF_ACME/catalog.sqlite* /var/backups/acme-newest/ && cp -p /var/backups/acme-older/* $HOME_OF_ACME/"
restart_it
'''
after = '''
put_back
sudo rm -r /var/backups/acme-older /var/backups/acme-newest
'''
+++

## What happened {#when}

Each [tenant](@/docs/glossary.md#tenant) has a database, the file `catalog.sqlite`, with its list of [vCons](@/docs/glossary.md#vcon) and its
audit log. The server keeps proof elsewhere of how far that log had come. At its last
start the log was shorter than the proof, or different: somebody put back an older copy
of the file. Records would be missing, so the server refuses all requests of this tenant
except `GET /health`. The other tenants are served.

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 503,
  "title": "The tenant's audit log is behind the server checkpoint",
  "type": "https://vcon-server.com/problems/audit-rolled-back"
}
```

## What to do {#what-to-do}

This is for the operator of the server.

1. Stop the server, and let it name the tenant. The check ends with status 1 when it
   finds something:

   ```sh
   sudo systemctl stop vcon-server
   { sudo -u vcon vcon-server check --config $CONFIG 2>/dev/null || true; } | jq -r 'select(.name) | "\(.name): \(.problems[])"'
   ```

   ```text
   acme: its audit log is behind the newest server checkpoint: its catalog was put back from an older copy, and serve refuses its requests; put back the newest copy of its catalog
   ```

2. Put back the newest `catalog.sqlite` of the tenant, with the files `-wal` and `-shm`
   beside it if there are any. It is the one that was there before somebody replaced it.
   Keep the older one until all is well:

   ```sh
   FILES=/var/lib/vcon-server/tenants/$TENANT
   sudo mkdir -p /var/backups/acme-put-aside
   sudo sh -c "mv $FILES/catalog.sqlite* /var/backups/acme-put-aside/"
   sudo sh -c "cp -p /var/backups/acme-newest/catalog.sqlite* $FILES/"
   sudo systemctl start vcon-server
   ```

If the newest copy is lost, do not put back one file: restore
[the whole data directory](@/docs/backup-and-restore.md#restore-the-data-directory) from
one backup. Its parts then fit together.

The server removes no content of a tenant that it refuses. The vCons that were stored
after the older copy are still there when the newest database is back.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --retry 10 --retry-delay 1 --retry-connrefused "$URL/vcons" -H "Authorization: Bearer $KEY" 2>/dev/null
```

```text
200
```

## Can I send the request again?

Yes, after the repair. Nothing was read or stored before that.

## Related

- [Audit logs](@/docs/audit-logs.md)
- [Back up and restore](@/docs/backup-and-restore.md)
