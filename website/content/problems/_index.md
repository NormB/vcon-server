+++
title = "Problem types"
description = "What each error answer of vcon-server means and how to repair it. Find yours by its type, its status code, its text, or by what you were doing."
sort_by = "title"
template = "problems.html"
page_template = "problem.html"

[extra]
# What a status code means, in the order of the table.
statuses = [
  [400, "The request itself is not formed as it must be"],
  [401, "The server does not know who asks"],
  [403, "The server knows who asks, and this is not allowed"],
  [404, "There is nothing under this address or id"],
  [405, "The address is right and the method (GET, POST, ...) is not"],
  [408, "The request took too long to arrive"],
  [409, "It does not fit what is stored now"],
  [410, "It was there and was deleted"],
  [412, "The vCon was changed after you read it"],
  [413, "Too large"],
  [415, "The Content-Type is not one this address takes"],
  [422, "The request arrived, and its content is refused"],
  [428, "A header is missing that protects a change"],
  [429, "Too many requests in a short time"],
  [500, "The server or its storage has a fault"],
  [503, "The server cannot do it now; most of these pass"],
  [507, "No room is left"],
]
# What a reader was doing. Each problem page names one or more of these in
# `[extra] areas`; tests in scripts/test_docs_test.py hold the two together.
areas = [
  ["access", "Sending any request with a key"],
  ["store", "Storing or replacing a vCon"],
  ["content", "Storing, and the content of the vCon is refused"],
  ["signed", "Storing a signed or an encrypted vCon"],
  ["read", "Reading, listing or searching"],
  ["consent", "Reading for a tenant that requires consent"],
  ["erase", "Deleting, erasing a party, legal holds"],
  ["admin", "Administering tenants, keys and settings"],
  ["mcp", "Calling a tool over MCP"],
  ["server", "Any request, while the server has a fault"],
]
# For the test run of these pages (scripts/docs_test.py): how a page's
# `before` and `after` change the server's configuration and take it back.
before = '''
wait_for_it() { curl -sS -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused "$URL/health" 2>/dev/null; }
restart_it() { sudo systemctl reset-failed vcon-server; sudo systemctl restart vcon-server; wait_for_it; }
try_with() { sudo cp -p "$CONFIG" keep.toml; printf "$1" | sudo tee -a "$CONFIG" >/dev/null; restart_it; }
put_back() { sudo cp -p keep.toml "$CONFIG"; restart_it; }
settings() { curl -sS -f -o /dev/null -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d "$1"; }
small() { printf '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c%s", "created_at": "2026-12-27T12:00:00Z", "parties": []}' "$1"; }
b64u() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
x5c() { openssl x509 -in "$1-cert.pem" -outform DER | openssl base64 -A; }
signers() { local who; for who in signer stranger; do openssl req -x509 -newkey rsa:2048 -nodes -keyout "$who.pem" -out "$who-cert.pem" -days 2 -subj "/CN=$who" 2>/dev/null; done; }
sign_it() { # a vCon, the protected header, header, and who signs
  local payload head; payload=$(printf '%s' "$1" | b64u); head=$(printf '%s' "$2" | b64u)
  jq -cn --arg p "$payload" --arg h "$head" --argjson u "$3" --arg s "$(printf '%s.%s' "$head" "$payload" | openssl dgst -sha256 -sign "${4:-signer}.pem" | b64u)" \
    '{payload: $p, signatures: [{protected: $h, header: $u, signature: $s}]}'
}
'''
+++

## What an error looks like

When vcon-server refuses a request, its answer is a small JSON document.
This one is for a date that is not written as it must be:

```json
{
  "detail": "created_at is an RFC 3339 date and time with an offset.",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/created_at",
  "rule": "4.1.5-date",
  "status": 422,
  "title": "A date is not an RFC 3339 date and time",
  "type": "https://vcon-server.com/problems/bad-date"
}
```

| Member | What it tells you |
|---|---|
| `type` | Which error it is. It is also the address of the help page |
| `title` | The same in one sentence |
| `status` | The HTTP status code |
| `detail` | Why, in this case. Only some errors have it |
| `pointer` | The place in the vCon that is wrong: `/dialog/0/start` is the member `start` of the first entry in `dialog`. Counting starts at 0 |
| `rule`, `draft` | The rule that is broken: the section number in the named draft of the vCon standard, and a short name |

A few errors have more members. Their pages explain them. No error repeats
any part of your request, so you can write it to a log.

**In a program,** act on `type` or on `status`. The words of `title` and
`detail` can change. Treat a `type` that you do not know by its status code.

### Find the place in your vCon {#find-the-place}

Give the `pointer` of the answer to `jq`, and it prints what is there. Here it is
`/dialog/0/start`:

```sh
printf '%s' '{"vcon": "0.5.0", "dialog": [{"type": "text", "start": "12:00"}]}' > call.vcon
jq -c --arg at /dialog/0/start 'getpath($at | split("/")[1:] | map(tonumber? // .))' call.vcon
```

```text
"12:00"
```

`null` means that something is missing at this place. An empty `pointer` is the vCon
as a whole.

The server names the first fault only. To check a file until nothing is left,
without storing it, use [`vcon-client check`](@/docs/vcon-client.md). It has the same
rules and the same answers.

## If your answer is not one of these

- **`curl: (6)`, `(7)` or `(60)`:** the request did not reach the server. See
  [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **A web page, or an error from another program:** a proxy in front of the
  server answered. Look into the log of the proxy.
- **An answer of `POST /mcp` without a `type`:** the message was not one that
  MCP allows. See [MCP](@/docs/mcp.md).
- **Status 429 without a body:** the web console sent too many reports of
  blocked page content. See [the console](@/docs/console.md#reports-of-a-broken-policy).
- **`vcon-server` does not start, or a command of it stops:** see
  [when it does not start](@/docs/getting-started.md#when-it-does-not-start).

## Set up the commands of these pages {#commands}

The commands on the help pages use five variables. Set them once in the shell
in which you want to try the commands. The values here are those of a server
that was made with [getting started](@/docs/getting-started.md); write your own
host name where you have one.

The address of the server, and the certificate that `curl` is to trust. Leave
out the second line if your certificate comes from a public authority:

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
```

On the server itself, the configuration file and the id of your tenant. A
[tenant](@/docs/glossary.md) is one customer or department on the server, with
vCons and keys of its own. Here it is called `acme`:

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
```

Two keys for trying things out. `KEY` may do everything in the tenant, and
`OPS` is the key of an operator, who manages tenants. Both end after one day:

```sh
KEY=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --label try-tenant --expires-days 1 \
  --scope read --scope write --scope delete --scope legal --scope audit --scope tenant_admin \
  --config $CONFIG | jq -r .token)
OPS=$(sudo -u vcon vcon-server key create --operator --label try-operator --expires-days 1 \
  --config $CONFIG | jq -r .token)
```

Check it:

```sh
curl -sS "$URL/health" -H "Authorization: Bearer $KEY"
```

```text
{"status":"ok"}
```

**You have only a key, and no access to the server:** set `URL` and `KEY`,
and leave out the commands that begin with `sudo`. They are for the operator
of the server, to whom you can send the address of the help page.

The answers on these pages are copied from a running server, and the project's
tests run the commands again, except where a page says why not. What stands
between `<` and `>` in an answer is different on your server.
