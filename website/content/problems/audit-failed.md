+++
title = "audit-failed"
template = "problem.html"
[extra]
status = 503
problem_title = "The audit record could not be written"
areas = ["server"]
needs = "a server whose disk is full"
before = '''
DATA=/var/lib/vcon-server
sudo systemctl stop vcon-server
sudo cp -a "$DATA" whole-data
sudo mount -t tmpfs -o "size=$(($(sudo du -sk "$DATA" | cut -f1) + 2048))k,mode=700,uid=$(id -u vcon),gid=$(id -g vcon)" tmpfs "$DATA"
sudo cp -a whole-data/. "$DATA/"
restart_it
curl -sS -f -o /dev/null "$URL/health" -H "Authorization: Bearer $KEY"
sudo dd if=/dev/zero of="$DATA/fill" bs=4k status=none 2>/dev/null || true
'''
after = '''
sudo systemctl stop vcon-server
sudo umount /var/lib/vcon-server
sudo rm -rf whole-data
restart_it
'''
+++

## What happened {#when}

The server writes down every request in its audit log. It could not, so it did not
carry out the request: nothing may happen here without a record. The usual cause is a
full disk.

```sh
curl -sS "$URL/health" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 503,
  "title": "The audit record could not be written",
  "type": "https://vcon-server.com/problems/audit-failed"
}
```

There is one exception. When an operator changes something about a [tenant](@/docs/glossary.md#tenant), the change is
written into two logs, first that of the operators and then that of the tenant. If only
the second fails, you get this answer and **the change was made**. Look before you
repeat it.

## What to do {#what-to-do}

This is for the operator of the server.

1. Look at the disk:

   ```sh
   df -h --output=pcent,avail /var/lib/vcon-server
   ```

   ```text
   Use% Avail
   100%     0
   ```

2. Make room, or make the disk larger. Do not delete anything in the data directory by
   hand. Find what is large beside it:

   ```sh
   sudo du -xsh /var/log /var/lib/vcon-server 2>/dev/null
   ```

   ```text
   <size>	/var/log
   <size>	/var/lib/vcon-server
   ```

3. If the disk is not full, the database of the server may be damaged. Stop the server
   and run [`vcon-server check`](@/docs/command-line.md#checking).

In this example something else had filled the disk:

```sh
sudo rm /var/lib/vcon-server/fill
```

## How to see that it is repaired

The server goes on by itself, without a restart:

```sh
curl -sS "$URL/health" -H "Authorization: Bearer $KEY"
```

```text
{"status":"ok"}
```

## Can I send the request again?

Yes, with the exception above. Wait a little longer between the attempts each time.

## Related

- [`internal`](@/problems/internal.md): on a full disk, other requests get this one.
- [Audit logs](@/docs/audit-logs.md)
