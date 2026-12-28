+++
title = "internal"
template = "problem.html"
[extra]
status = 500
problem_title = "The server failed"
areas = ["server"]
needs = "a server that may not read the file of one vCon"
before = '''
UUID=01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c23
curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" \
  -d "{\"vcon\": \"0.5.0\", \"uuid\": \"$UUID\", \"created_at\": \"2026-12-27T12:00:00Z\", \"parties\": []}"
VERSION=$(curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $KEY" | jq -r '.[0].version')
sudo find "/var/lib/vcon-server/tenants/$TENANT/objects" -name "$VERSION" -exec chown root:root {} +
'''
+++

## What happened {#when}

Something in the server or its storage did not work: a full disk, a file that it may
not read, a storage service that does not answer. It is not about your request, and
the answer says no more, because the details are for the operator. A store that ends
this way has stored nothing.

```sh
curl -sS "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c23" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 500,
  "title": "The server failed",
  "type": "https://vcon-server.com/problems/internal"
}
```

## Check these, in this order {#what-to-do}

These are for the operator of the server.

### 1. The disk is full

```sh
df -h --output=pcent,avail /var/lib/vcon-server
```

```text
Use% Avail
<used> <free>
```

At `100%`, make room. The server then goes on without a restart. On a full disk
`GET /health` answers [`audit-failed`](@/problems/audit-failed.md).

### 2. The log names the cause

```sh
sudo journalctl -u vcon-server -p debug --since -10min -o cat | grep 'object could not be' | tail -n 1
```

```text
<time>  WARN vcon_server::store: a stored version's object could not be read kind=permission denied os_error=13
```

`permission denied` means that files belong to another user. This is what happens after
a command was run as `root`. See which, and give them back:

```sh
sudo find /var/lib/vcon-server ! -user vcon | wc -l
sudo chown -R vcon:vcon /var/lib/vcon-server
```

```text
1
```

### 3. The vCons are in an S3 bucket

The log shows whether the service did not answer, refused the key or took too long.
[When it does not start](@/docs/s3-storage.md#when-it-does-not-start) has each message
and what to do. The server does not have to be restarted when the service is back.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c23" -H "Authorization: Bearer $KEY"
```

```text
200
```

## Can I send the request again?

Yes. Wait between the attempts, a little longer each time. Storing the same bytes
twice is safe.

## Related

- [`damaged`](@/problems/damaged.md): the file can be read, and its content is wrong.
- [The log of the server](@/docs/operations.md#logs)
- If nothing here fits, [report it](https://github.com/NormB/vcon-server/issues) with
  the lines of the log from that minute.
