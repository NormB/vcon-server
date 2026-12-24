+++
title = "unknown-tool"
template = "problem.html"
[extra]
status = 404
problem_title = "No tool has the name"
+++

## When

An MCP `tools/call` named a tool this server does not have, or, since 0.7.0, one that writes and that the setting `mcp.write_tools` does not name. The refusal is recorded in the audit log under the action `mcp`.

## What to do

Call `tools/list` for the tools the key may call, and use one of their names. For a tool that writes, ask the server's operator to name it: see [tools that write](@/docs/mcp.md#tools-that-write).
