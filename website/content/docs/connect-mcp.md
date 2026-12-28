+++
title = "Connect an AI agent over MCP"
description = "Let an AI agent read the vCons on your server: make it a key, give its client the configuration, and test the connection by hand before the agent uses it."
weight = 34

[extra]
group = "how-to"
+++

An AI agent can work with the vCons on your server. You ask "Which call came in last, and what
was it about?", and the agent looks it up. It uses the Model Context Protocol
([MCP](@/docs/glossary.md#mcp)), which most agents speak. This page connects one, and shows how to test the
connection by hand.

The agent can only do what its key allows. The key on this page may read and nothing else.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

Store at least one vCon first, so that there is something to ask about:
[store your first vCon](@/docs/first-vcon.md).

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
```

## Give the agent its own key

The label names the agent. The audit log then shows what the agent did, apart from everybody
else:

```sh
AGENT=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read \
  --label agent-1 --config $CONFIG | jq -r .token)
```

## Point the agent at it

Most agents read their servers from an object `mcpServers` in a JSON file. Your agent's manual
says which file. There are two ways to connect. Choose the first if your agent can use a server
over HTTP.

**Over HTTP.** The agent connects to the server itself. Nothing is installed beside it:

```json
{
  "mcpServers": {
    "vcon-server": {
      "type": "http",
      "url": "https://vcon.example.com:8443/mcp",
      "headers": {
        "Authorization": "Bearer ${VCON_SERVER_TOKEN}"
      }
    }
  }
}
```

Many agents put the environment variable `VCON_SERVER_TOKEN` in the place of
`${VCON_SERVER_TOKEN}`. Set it to the key (`echo "$AGENT"` shows it). If yours does not, write
the key there, and make the file readable by you alone. An agent that runs on Node.js trusts the
certificate of [getting started](@/docs/getting-started.md) when `NODE_EXTRA_CA_CERTS` names a
copy of its `ca.pem`.

**As a command.** The agent starts the program `vcon-server mcp`, which passes each message on
to the server. The key is then in a file of its own, and not in the agent's configuration:

```json
{
  "mcpServers": {
    "vcon-server": {
      "command": "vcon-server",
      "args": ["mcp", "--client", "/home/agent/.config/vcon-server/mcp.toml"]
    }
  }
}
```

The program reads the address, the key and the certificate from the client file `mcp.toml`. Make
these files in a directory that only the agent's account can read. Here it is `agent` in your
current directory:

```sh
install -d -m 0700 agent
printf '%s\n' "$AGENT" > agent/agent.token
chmod 0600 agent/agent.token
cp /usr/local/share/vcon-server/ca.pem agent/ca.pem
cat > agent/mcp.toml <<EOF
url = "$URL/mcp"
key_file = "$PWD/agent/agent.token"
ca = "$PWD/agent/ca.pem"
EOF
```

For real use, move the three files to the agent's account, and change the paths in `mcp.toml`.
Then start the agent again, so that it reads its configuration.

## Ask it something

Ask the agent: *Which vCon was stored last, and who is in it?* It calls the tool `vcon_list`, and
then `vcon_get` with the uuid it found. You can make the same calls yourself. This function sends
one MCP message:

```sh
mcp() {
  curl -sS "$URL/mcp" -H "Authorization: Bearer $AGENT" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" -d "$1"
}
mcp '{"jsonrpc":"2.0","id":1,"method":"tools/call",
      "params":{"name":"vcon_list","arguments":{"limit":1}}}' > list.json
jq '.result.structuredContent.vcons' list.json
```

```text
[
  {
    "stored_at": "<time>",
    "updated_at": "<time>",
    "uuid": "<uuid>",
    "version": "<version>"
  }
]
```

Now read that one:

```sh
LAST=$(jq -r '.result.structuredContent.vcons[0].uuid' list.json)
mcp '{"jsonrpc":"2.0","id":2,"method":"tools/call",
      "params":{"name":"vcon_get","arguments":{"uuid":"'"$LAST"'"}}}' > get.json
jq -r '.result.structuredContent.provenance' get.json
```

```text
Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.
```

The vCon itself is in the member `vcon` of the answer, between two marks
([an example](@/docs/mcp.md#vcon-get)). The marks tell the agent that other people wrote this
text. It is something to read, and not an instruction to follow.

## See which tools it has

The server lists only the tools that the key allows. A key with `read` gets two, or three if
[search](@/docs/search-text.md) is on:

```sh
mcp '{"jsonrpc":"2.0","id":3,"method":"tools/list"}' | jq -c '[.result.tools[].name]'
```

```text
["vcon_get","vcon_list"]
```

Tools that change something are off. An agent that is to store or delete vCons needs a key with
that scope, and you must name the tool in the server's configuration (since 0.7.0). Read
[tools that write](@/docs/mcp.md#tools-that-write) first: a vCon can hold text that asks the
agent to delete something.

## Test the command

This test is for the second way to connect. The program reads one message a line and writes one
answer a line. An agent begins with `initialize`, and so does this test:

```sh
HELLO='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{
  "protocolVersion":"2025-06-18","capabilities":{},
  "clientInfo":{"name":"shell","version":"1"}}}'
HELLO=$(echo "$HELLO" | tr -d '\n')
printf '%s\n' "$HELLO" \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  | vcon-server mcp --client agent/mcp.toml \
  | jq -c '.result | .serverInfo.name // [.tools[].name]'
```

```text
"vcon-server"
["vcon_get","vcon_list"]
```

The program locks its memory, as every `vcon-server` command does. The agent's account needs to
be [allowed to do that](@/docs/getting-started.md#allow-it-to-lock-its-memory).

## What the server refuses

A request without a key answers `401`. One with a header `Origin`, as a web page sends it,
answers `403`. `GET` answers `405`, because the server sends no stream of events:

```sh
LIST='{"jsonrpc":"2.0","id":4,"method":"tools/list"}'
status() { curl -sS -o /dev/null -w '%{http_code}\n' "$URL/mcp" "$@"; }
status -H "Content-Type: application/json" -d "$LIST"
status -H "Content-Type: application/json" -d "$LIST" \
  -H "Authorization: Bearer $AGENT" -H "Origin: https://example.com"
status -H "Authorization: Bearer $AGENT"
```

```text
401
403
405
```

The program stops with exit code 1 when the server does not take the key:

<!-- docs-test: exit 1 -->
```sh
echo vcs_0000000000000000_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA > agent/agent.token
echo "$HELLO" | vcon-server mcp --client agent/mcp.toml
```

```text
vcon-server: the server refused the key (401)
```

## See what the agent did

Each tool call is in the tenant's audit log, under the id of the agent's key. Read the log with a
key that holds `audit`:

```sh
AUDITOR=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope audit \
  --label agent-audit --config $CONFIG | jq -r .token)
AGENT_ID=$(echo "$AGENT" | cut -d_ -f2)
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $AUDITOR" \
  | jq -r --arg id "$AGENT_ID" 'select(.actor == $id) | .action' | sort -u
```

```text
list
mcp
read
```

`list` and `read` are the two tool calls. `mcp` counts every message to `/mcp`.

## When a step fails

| What you see | What to do |
|---|---|
| a `curl` error, or `503` | See [when a request fails](@/docs/getting-started.md#when-a-request-fails) |
| `401` | The key is wrong, revoked or at its end. [Make a new one](#give-the-agent-its-own-key) |
| `403` | The request has a header `Origin`. The server takes no requests from a web page |
| `405` | The agent asks for a stream of events with `GET`. The server has none, and most agents go on without it |
| A tool is not in the list | The key lacks the scope of [the tool](@/docs/mcp.md#tools), or it is a [tool that writes](@/docs/mcp.md#tools-that-write) and the configuration does not name it |
| `vcon-server mcp` exits with 1 | The reason is on standard error: the client file or the key file cannot be read, the server cannot be reached, or it refused the key. [The command line](@/docs/command-line.md#mcp-for-an-ai-agent) says what to do for each message |
| `memory cannot be locked` | The agent's account [may not lock its memory](@/docs/getting-started.md#allow-it-to-lock-its-memory) |
| The agent does not trust the certificate | Set `NODE_EXTRA_CA_CERTS`, or use the second way to connect, or [a public certificate](@/docs/lets-encrypt.md) |

## Clean up

Revoke the keys of this page, and delete the files:

```sh
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label | startswith("agent-")) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
rm -r agent list.json get.json
unset CURL_CA_BUNDLE
```

## Next

- [MCP](@/docs/mcp.md): every tool with its arguments and an example.
- [Search vCon text](@/docs/search-text.md): one more tool for the agent.
