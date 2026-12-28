+++
title = "invalid-arguments"
template = "problem.html"
[extra]
status = 422
problem_title = "The arguments do not fit the tool"
areas = ["mcp"]
+++

## What happened {#when}

An AI agent called a tool of the server over [MCP](@/docs/mcp.md), and the arguments were not
those that the tool takes: one is missing, one has the wrong form, or one is not known. The
tool did not run.

Here `vcon_get` is called without the uuid of the [vCon](@/docs/glossary.md#vcon):

```sh
mcp() {
  curl -sS "$URL/mcp" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
    -H "Accept: application/json, text/event-stream" -d "$1"
}
mcp '{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "vcon_get", "arguments": {}}}' | jq .error.data
```

```text
{
  "detail": "uuid is missing. The tool takes cursor, max_bytes, purpose and uuid.",
  "status": 422,
  "title": "The arguments do not fit the tool",
  "type": "https://vcon-server.com/problems/invalid-arguments"
}
```

## Check these, in this order {#what-to-do}

### 1. Compare the names

`detail` says which argument is missing or has the wrong form, and which ones the tool takes.
It does not repeat what was sent. The list of tools has the same for each tool:

```sh
mcp '{"jsonrpc": "2.0", "id": 2, "method": "tools/list"}' \
  | jq -c '.result.tools[] | select(.name == "vcon_get") | .inputSchema | {takes: (.properties | keys), needs: .required}'
```

```text
{"takes":["cursor","max_bytes","purpose","uuid"],"needs":["uuid"]}
```

An argument that is not in the list is refused, not passed over.

### 2. Compare the forms

- A number is a number: `10`, not `"10"`.
- `uuid` has 36 characters, with hyphens.
- `cursor` is the `next_cursor` of the answer before, unchanged.
- `vcon`, for storing, is the vCon as **text** in quotes, not as an object.

[The tools](@/docs/mcp.md#tools) has each argument with an example.

### 3. The agent has an old list

An agent often reads the list of tools only when it starts. After an update of the server, start
the agent again.

## How to see that it is repaired

The call is taken. Here the vCon is not there, and that is the answer of the tool itself:

```sh
mcp '{"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "vcon_get", "arguments": {"uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2cff"}}}' \
  | jq -c '.result.structuredContent | {status, title}'
```

```text
{"status":404,"title":"No vCon has the uuid"}
```

## Can I send the request again?

Yes, with other arguments. With the same ones the answer stays the same.

## Related

- [`unknown-tool`](@/problems/unknown-tool.md): the name of the tool is wrong.
- [Connect an AI agent](@/docs/connect-mcp.md)
