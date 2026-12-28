+++
title = "timeout"
template = "problem.html"
[extra]
status = 408
problem_title = "The body did not arrive in time"
areas = ["store"]
needs = "a server that waits two seconds, <code>limits.timeouts.read = 2</code>, in place of the usual 60"
before = '''
try_with '\n[limits.timeouts]\nread = 2\n'
'''
after = '''
put_back
'''
+++

## What happened {#when}

The request began, and its content did not arrive completely within the time that the
server waits, 60 seconds unless the configuration says otherwise. Nothing was stored.

Here the sender stops for four seconds in the middle:

```sh
{ echo '{'; sleep 4; } | curl -sS -X POST "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --upload-file - | jq .
```

```text
{
  "status": 408,
  "title": "The body did not arrive in time",
  "type": "https://vcon-server.com/problems/timeout"
}
```

## Check these, in this order {#what-to-do}

### 1. The line is too slow for the size

`curl` measures it. Compare the time with the limit of the server:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1e", "created_at": "2026-12-27T12:00:00Z", "parties": []}' > call.vcon
curl -sS -o /dev/null -w '%{http_code} %{size_upload} bytes in %{time_total} s\n' "$URL/vcons" \
  -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon
```

```text
201 118 bytes in <seconds> s
```

Send less: compress the [vCon](@/docs/glossary.md#vcon) with `gzip`, or keep recordings outside it. See
[`too-large`](@/problems/too-large.md).

### 2. The sending program waits for something

It opened the request before it had the content, for example while it reads from
another service. Let it get everything first and send then.

### 3. The time is too short for your network

The operator can give more, then restart the server:

```toml
[limits.timeouts]
read = 180
```

## Can I send the request again?

Yes. The request was not carried out, and storing the same bytes twice is safe.

## Related

- [Connection limits](@/docs/configuration.md#connection-limits)
- [`bad-body`](@/problems/bad-body.md): the connection broke.
