+++
title = "rate-limited"
template = "problem.html"
[extra]
status = 429
problem_title = "Too many requests from this key or tenant"
areas = ["access", "mcp"]
needs = "a server that allows each key one request a second, <code>limits.rate.key = 1</code>"
before = '''
try_with '\n[limits.rate]\nkey = 1\n'
'''
after = '''
put_back
'''
+++

## What happened {#when}

The operator of the server set how many requests a second are allowed, and there were
more. This one was not carried out.

This sends 20 requests at once, each answer into a file, and prints the first refusal:

```sh
curl -sS --parallel --parallel-immediate -o "answer-#1" "$URL/key?[1-20]" -H "Authorization: Bearer $KEY"
cat answer-* | jq -s "map(select(.status == 429)) | .[0]"
```

```text
{
  "limit": "key",
  "retry_after_ms": <milliseconds>,
  "status": 429,
  "title": "Too many requests from this key or tenant",
  "type": "https://vcon-server.com/problems/rate-limited"
}
```

`retry_after_ms` is how long to wait, in milliseconds. The header `Retry-After` has the
same in whole seconds.

## Check these, in this order {#what-to-do}

### 1. `limit` is `key`: this key alone sends too much

Let the program wait as long as the answer says, or send evenly. `curl` can do it by
itself:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --retry 5 "$URL/key" -H "Authorization: Bearer $KEY"
```

```text
200
```

If several programs share the key, give each its own.

### 2. `limit` is `tenant`: all keys of your tenant together send too much

Another program may be the cause. The log of the server says that there were refusals:

```sh
sudo journalctl -u vcon-server -o cat | grep 'limits.rate' | tail -n 1
```

```text
<time>  WARN vcon_server::api: requests were refused by limits.rate this minute; the audit log counts them by key
```

Which key it was is in the audit log of the [tenant](@/docs/glossary.md#tenant), as `rate_limited`, with the id of
the key and the number of refusals. The server writes this record at the end of each
minute. See [the records of the audit log](@/docs/audit-log-records.md).

### 3. There is no `limit`: it was a tool call over MCP

One key may call 100 tools a second, unless `mcp.calls_per_second` says otherwise.

### 4. The limit is too low for what you do

The operator raises it for everybody in `[limits.rate]`, or for one tenant without a
restart:

```sh
sudo -u vcon vcon-server tenant limits "$TENANT" --key-rate 50 --config $CONFIG | jq -c .limits.key_rate
```

```text
{"source":"tenant","value":50}
```

This takes it back to the value of the server:

```sh
sudo -u vcon vcon-server tenant limits "$TENANT" --key-rate default --config $CONFIG | jq -c .limits.key_rate
```

```text
{"source":"server","value":1}
```

## Can I send the request again?

Yes, after the time in the answer. A request that is refused is not carried out, so
nothing happens twice.

## Related

- [Tenant limits](@/docs/tenant-limits.md)
- [`search-limited`](@/problems/search-limited.md): searches have a limit of their own.
