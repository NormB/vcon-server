+++
title = "at-capacity"
template = "problem.html"
[extra]
status = 503
problem_title = "Too many tool calls are running"
areas = ["mcp"]
needs = "a server that runs one tool call at a time, <code>mcp.concurrent = 1</code>, and a large vCon"
before = '''
try_with '\n[mcp]\nconcurrent = 1\n'
jq -n '{vcon: "0.5.0", uuid: "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c60", created_at: "2026-12-27T12:00:00Z", parties: [], subject: ("word " * 2000000)}' > large.vcon
curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @large.vcon
'''
after = '''
put_back
rm large.vcon answer-*
'''
+++

## What happened {#when}

AI agents were calling tools of the server over [MCP](@/docs/glossary.md#mcp), and as many calls as the server runs at the
same time were running already: 100, unless the operator set another number. This one was
refused at once. It did not run, and it does not wait in a queue.

This sends 12 calls together to a server that runs one at a time, and prints the first refusal:

```sh
curl -sS --parallel --parallel-immediate -o 'answer-#1' "$URL/mcp?[1-12]" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "vcon_get", "arguments": {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c60"}}}'
cat answer-* | jq -s 'map(.error.data | select(.)) | .[0]'
```

```text
{
  "status": 503,
  "title": "Too many tool calls are running",
  "type": "https://vcon-server.com/problems/at-capacity"
}
```

The refusal comes in the member `error` of the MCP answer. The HTTP answer around it is `200`.

## Check these, in this order {#what-to-do}

1. **Wait a second and call again.** If it is refused again, wait twice as long each time.
2. **Look for an agent that sends many calls together.** Let it make one after the other.
   `vcon_list` gives many [vCons](@/docs/glossary.md#vcon) in one call.
3. **If it happens on a normal day,** the operator raises `mcp.concurrent` and restarts the
   server. Each call that runs holds its answer in memory. See
   [the configuration](@/docs/configuration.md).

## How to see that it is repaired

One call alone gets its answer:

```sh
curl -sS "$URL/mcp" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "vcon_list", "arguments": {}}}' | jq -c 'has("result")'
```

```text
true
```

## Can I send the request again?

Yes, after a short wait. The call did not run, so nothing is done twice.

## Related

- [`rate-limited`](@/problems/rate-limited.md): one key sent too many calls in a second.
- [MCP](@/docs/mcp.md#tool-calls)
