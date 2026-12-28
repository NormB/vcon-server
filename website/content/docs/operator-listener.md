+++
title = "Operator listener"
description = "Give operator keys an address of their own that the public cannot reach, so that a stolen operator key is of no use on the address your tenants use."
weight = 37

[extra]
group = "how-to"
+++

An [operator key](@/docs/glossary.md#operator-key) can make tenants, make keys and remove data. By default your server
takes it on the same address as every other key. So whoever steals one can use it from any place that reaches your
server.

This page gives operators a second address. After that, the address for everybody else refuses such a key, even a
valid one:

```text
$ curl https://vcon.example.com:8443/admin/tenants -H "Authorization: Bearer $OPERATOR"
{"status":403,"title":"This listener does not serve this kind of key","type":"https://vcon-server.com/problems/wrong-listener"}
$ curl https://vcon.example.com:8444/admin/tenants -H "Authorization: Bearer $OPERATOR" | jq -r '.[].name'
acme
```

**Do you need it?** Yes, if people or programs that you do not trust with everything can reach the server: from the
internet, or from a network that many share. If only you can reach the server, leave it as it is.

| Address | Takes | Refuses |
|---|---|---|
| `listen`, the one you have | [tenant](@/docs/glossary.md#tenant) keys: vCons, legal, audit, MCP | operator keys |
| `operator.listen`, the new one | operator keys: tenants, keys, the admin log, MCP, `GET /metrics` and `GET /admin/inventory` | tenant keys |

The new address can be one that only the host itself reaches. You then come in through an SSH tunnel. It can also be on
a network for administrators.

## Before you start

- **The server** from [getting started](@/docs/getting-started.md), and a shell on its host with `sudo`.
  The configuration changes and the server restarts. Requests
  wait or fail for the few seconds that takes.
- **A port for the operator listener** that nothing else uses. This page
  uses `8444` on the loopback address `127.0.0.1`.
- **A way for operators to reach that address.** On the loopback address,
  that is a shell on the host or an SSH tunnel to it
  ([from another machine](#reach-it-from-another-machine)). On a management
  network's address, it is that network, and a firewall rule that lets only
  operators' machines reach the port.
- **A list of everything that uses an operator key over HTTP today**,
  because each must move to the new address:
  - scripts and jobs that call the `/admin/` routes;
  - an [MCP](@/docs/glossary.md#mcp) client or `vcon-server mcp` client file that holds an operator
    key ([connect an AI agent](@/docs/connect-mcp.md));
  - bookmarks of the [console](@/docs/console.md) that operators sign in
    at;
  - a monitor that asks `/health` with an operator key, such as the
    `metrics` key `monitor` that getting started makes. Point it at the
    operator listener, or give it a key with one [scope](@/docs/glossary.md#scope) on a tenant that
    holds nothing;
  - a scraper of `GET /metrics`, and `vcon-server fleet inventory`. Point
    each at the operator listener: no tenant key may read either.
- **Changes on other systems:**
  - A reverse proxy in front of the server no longer needs to pass
    `/admin/` on the public name. Take that rule out, and do not add the
    operator listener as an upstream of the public name.
  - A firewall needs no new rule for an operator listener on the loopback
    address. For one on another address, allow the port from operators'
    machines only.
- **One shell for the steps.** Later steps use variables that earlier steps set. `export CURL_CA_BUNDLE=…` tells
  `curl` which certificate to trust. Leave it out if yours comes from a public authority.

## Steps

1. Set the variables the steps use, and make an operator key and a tenant
   key to check with. `key create` runs beside the server:

   ```sh
   CONFIG=/etc/vcon-server/vcon-server.toml
   export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
   URL=https://vcon.example.com:8443
   OPS_URL=https://vcon.example.com:8444
   TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
     | jq -r 'select(.name == "acme") | .id')
   KEY_OPS=$(sudo -u vcon vcon-server key create --operator \
     --label listener-ops --config $CONFIG | jq -r .token)
   KEY_READ=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read \
     --label listener-read --config $CONFIG | jq -r .token)
   ```

2. Before the change, the one listener serves the operator key:

   ```sh
   curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants" \
     -H "Authorization: Bearer $KEY_OPS"
   ```

   ```text
   200
   ```

3. Add the table to the end of the configuration:

   ```sh
   printf '\n[operator]\nlisten = "127.0.0.1:8444"\n' | sudo tee -a $CONFIG >/dev/null
   ```

   The operator listener presents the certificate in `tls.cert`, like the
   tenant listener. To give it one of its own, see
   [a certificate of its own](#a-certificate-of-its-own).

4. Restart the server. Under systemd:

   <!-- docs-test: only systemd -->
   ```sh
   sudo systemctl restart vcon-server
   timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
   ```

   ```text
   answering
   ```

   Or, without systemd, stop it and start it again:

   <!-- docs-test: only no-systemd -->
   ```sh
   sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
   ```

   ```text
   {"pid":<pid>,"stopped":true}
   ```

   <!-- docs-test: only no-systemd; background serving -->
   ```sh
   sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
   ```

   ```text
   <time>  INFO vcon_server::serve: the operator listener is bound operator_listen=127.0.0.1:8444
   <time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
   …
   ```

   The server binds both addresses before it serves either. The line that
   names the operator listener comes first, so when the `serving` line is
   there, both listen.

## Check it

The operator key works on the operator listener:

```sh
curl -sS "$OPS_URL/admin/tenants" -H "Authorization: Bearer $KEY_OPS" | jq -r '.[].name'
```

```text
acme
```

The tenant listener refuses it, on an operator route and on every other:

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $KEY_OPS"; echo
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $KEY_OPS"
```

```text
{"status":403,"title":"This listener does not serve this kind of key","type":"https://vcon-server.com/problems/wrong-listener"}
403
```

The tenant key works on the tenant listener, and the operator listener
refuses it:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY_READ"
curl -sS -o /dev/null -w '%{http_code}\n' "$OPS_URL/vcons" -H "Authorization: Bearer $KEY_READ"
```

```text
200
403
```

A request with no key, or with a key the server does not know, is `401` on
both: only a valid key learns that it came to the wrong
listener.

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$OPS_URL/admin/tenants"
```

```text
401
```

Each refusal is counted in the [audit log](@/docs/audit-logs.md) as
`wrong_listener`, one record for each key and minute: in the admin log for
an operator key, and in the tenant's log for a tenant key. The operator
key's two refusals above are in the admin log, read here on the operator
listener:

```sh
curl -sS "$OPS_URL/admin/audit?limit=1000" -H "Authorization: Bearer $KEY_OPS" \
  | jq -c 'select(.action == "wrong_listener") | {action, status}' | sort -u
```

```text
{"action":"wrong_listener","status":403}
```

A `wrong_listener` record for an operator key that no operator sent is a
sign that the key has leaked: revoke it
([keys and scopes](@/docs/keys-and-scopes.md)).

## Reach it from another machine

An operator listener on `127.0.0.1` takes connections from the host
itself only. From another machine, carry the port over SSH and keep the
name the certificate holds:

<!-- docs-test: skip it needs a second machine and an SSH login on the host -->
```sh
ssh -N -L 8444:127.0.0.1:8444 you@vcon.example.com &
curl -sS --cacert ca.pem --resolve vcon.example.com:8444:127.0.0.1 \
  https://vcon.example.com:8444/admin/tenants -H "Authorization: Bearer $KEY_OPS"
```

`--resolve` sends the request for `vcon.example.com:8444` to the tunnel's
end on this machine, so the certificate's name still matches. For a
browser, add `127.0.0.1 vcon.example.com` to the machine's hosts file
while the tunnel is open, and open `https://vcon.example.com:8444/console/`.

Both listeners serve the [console](@/docs/console.md). An operator signs
in at the operator listener's address, and a tenant's people at the tenant
listener's. A key of the other kind is told to use the other address.

## A certificate of its own

The two listeners are two origins to a browser, and may be two names. To
have the operator listener present its own certificate, name the pair in
the table:

```toml
[operator]
listen = "127.0.0.1:8444"

[operator.tls]
cert = "/etc/vcon-server/operator-cert.pem"
key = "/etc/vcon-server/operator-key.pem"
```

Both keys of `[operator.tls]` are needed together. The key file follows the
same rule as `tls.key`: owned by the server's account, and not readable by
other users.

## Go back to one listener

Take the table out and restart. The one listener serves both kinds of key
again:

```sh
sudo sed -i '/^\[operator\]$/,$d' $CONFIG
```

That removes the table when it is the last thing in the file, as step 3
wrote it. Restart, under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl restart vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Or, without systemd:

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

<!-- docs-test: only no-systemd; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants" \
  -H "Authorization: Bearer $KEY_OPS"
```

```text
200
```

## When a step fails

- **`403`, [`wrong-listener`](@/problems/wrong-listener.md):** the key is
  valid and came to the listener that serves the other kind. Send an
  operator key to the address in `operator.listen` and a tenant key to the
  address in `listen`.
- **`vcon-server: the operator listening address cannot be bound: Address
  already in use`:** another program, or another vcon-server, has the
  port. Choose another port, or stop that program. Neither listener serves
  until both can be bound.
- **`vcon-server: configuration: operator.listen: … is the socket
  `listen` takes`:** the two addresses are the same socket, or one is the
  unspecified address (`0.0.0.0`) on the other's port. Give the operator
  listener a port of its own.
- **`vcon-server: the operator listener's TLS certificate or key cannot be
  used`:** the message names the key and the file; the fix is the one for
  `tls.key` in [getting started](@/docs/getting-started.md).
- **Connection refused from another machine:** the operator listener is on
  the loopback address, which only the host reaches. Use a tunnel
  ([from another machine](#reach-it-from-another-machine)), or put the
  listener on an address of a network operators are on.
- **A certificate error through a tunnel:** the request went to
  `127.0.0.1` or `localhost`, a name the certificate does not hold. Keep
  the certificate's name, with `--resolve` or a hosts entry.
- **The console's Tenants view no longer opens at the public address:**
  operators now sign in at the operator listener's address.
- **A script that used an operator key stopped working with `403`:** point
  it at the operator listener's address.

## Clean up

Revoke the two keys this page made:

```sh
for id in $(sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label == "listener-ops" or .label == "listener-read") | .id'); do
  sudo -u vcon vcon-server key revoke "$id" --config $CONFIG
done
unset CURL_CA_BUNDLE
```

## Next

- [Revoke and rotate keys](@/docs/rotate-keys.md): when an operator key was stolen.
- [Read several servers as a fleet](@/docs/fleet.md): one look at all your servers, over this address.
- [Configuration](@/docs/configuration.md): every setting of `[operator]`.
