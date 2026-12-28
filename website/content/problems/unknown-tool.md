+++
title = "unknown-tool"
template = "problem.html"
[extra]
status = 404
problem_title = "No tool has the name"
areas = ["mcp"]
+++

## What happened {#when}

An AI agent called a tool over [MCP](@/docs/mcp.md), and the server does not offer a tool of
this name. That is also the answer for a tool that exists and is switched off. From the start,
all tools that change something are off. Nothing was done.

```sh
mcp() {
  curl -sS "$URL/mcp" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
    -H "Accept: application/json, text/event-stream" -d "$1"
}
mcp '{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "vcon_store", "arguments": {"vcon": "{}"}}}' | jq .error.data
```

```text
{
  "status": 404,
  "title": "No tool has the name",
  "type": "https://vcon-server.com/problems/unknown-tool"
}
```

## Check these, in this order {#what-to-do}

### 1. The name

This prints the tools that the server offers to this key:

```sh
mcp '{"jsonrpc": "2.0", "id": 2, "method": "tools/list"}' | jq -c '[.result.tools[].name]'
```

```text
["audit_read","legal_get","legal_versions","vcon_get","vcon_list"]
```

### 2. It is a tool that changes something

The server tells an agent at the start which of these tools it offers:

```sh
mcp '{"jsonrpc": "2.0", "id": 3, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "shell", "version": "1"}}}' \
  | jq -r .result.instructions | grep -o 'No tool that writes.*'
```

```text
No tool that writes is served; the operator of the server can name some in mcp.write_tools.
```

The names are `vcon_store`, `vcon_replace`, `vcon_delete`, `legal_hold`, `legal_release`,
`legal_restore`, and those of `admin_` that make, change or remove something. The operator of
the server names the ones that may be used, in the configuration, and restarts the server:

```toml
[mcp]
write_tools = ["vcon_store"]
```

Read [tools that write](@/docs/mcp.md#tools-that-write) first. An agent reads what other people
have written, and such a text can ask it to delete something.

### 3. It is `vcon_search`

The search is off from the start. The operator turns it on: see
[search vCon text](@/docs/search-text.md).

## How to see that it is repaired

The tool is in the list of the first step. If it is not, although it is switched on, the key
lacks the [scope](@/docs/glossary.md#scope) for it.

## Can I send the request again?

Yes, when the tool is in the list.

## Related

- [`forbidden`](@/problems/forbidden.md): the tool is there, and the key may not call it.
- [`invalid-arguments`](@/problems/invalid-arguments.md)
