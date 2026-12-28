+++
title = "Set a listener's public origin for sessions"
description = "Preview: tell the server the address that browsers will use for it, so that it can keep sessions once people can sign in. Today there is no sign-in, so you can leave this out."
weight = 48

[extra]
group = "preview"
+++

**This does nothing yet.** One day people will sign in to vcon-server with a browser, and the browser will hold a
*session* in place of an API key. No way to sign in exists today, so no browser holds a session. Keys work without
anything on this page.

You can prepare one thing: the *public origin*. That is the part of the address up to the port, as the browser shows it,
such as `https://vcon.example.com:8443`. The server compares it with each request that comes with a session, and refuses
one that another website has sent. It cannot find the origin by itself, because a proxy may stand in front of it.

Until you set it, the server refuses every request with a session:

```text
{"status":403,"title":"The request does not come from this listener's own pages","type":"https://vcon-server.com/problems/bad-origin"}
```

After it, a request from the server's own page gets one step further. The answer is then `401`, because there is no
session to find.

## Before you start

- **The server** from [getting started](@/docs/getting-started.md), with its tenant `acme`, and a shell on its host with
  `sudo`. The configuration changes and the server restarts. Requests
  wait or fail for the few seconds that takes.
- **The origin browsers use**, written as the address bar shows it:
  `https://`, the host in lower case, and the port unless it is 443, with
  no path and no `/` at the end. This page uses
  `https://vcon.example.com:8443`.
- **Changes on other systems:**
  - A reverse proxy in front of the server must pass the browser's
    `Cookie`, `Origin` and `Sec-Fetch-Site` request headers and the
    server's `Set-Cookie` response header without change, and must serve
    the public origin over HTTPS. The public origin is then the proxy's
    address, not the address in `listen`.
  - With an [operator listener](@/docs/operator-listener.md), give it a
    host name of its own in DNS (and in its certificate) before you set
    `operator.public_origin`: a browser keeps a cookie by host and not by
    port, so the server refuses two public origins on one host.
  - A firewall needs no new rule: sessions use the listeners' own ports.
- **One shell for the steps.** Later steps use variables that earlier steps set. `export CURL_CA_BUNDLE=…` tells
  `curl` which certificate to trust. Leave it out if yours comes from a public authority.

## Steps

1. Set the variables the steps use, and make an [operator key](@/docs/glossary.md#operator-key) and a tenant
   key to check with. `key create` runs beside the server. `COOKIE` is a
   session cookie as a browser sends it, with an id no session has:

   ```sh
   CONFIG=/etc/vcon-server/vcon-server.toml
   export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
   URL=https://vcon.example.com:8443
   TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
     | jq -r 'select(.name == "acme") | .id')
   KEY_OPS=$(sudo -u vcon vcon-server key create --operator \
     --label origin-ops --config $CONFIG | jq -r .token)
   KEY_READ=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read \
     --label origin-read --config $CONFIG | jq -r .token)
   COOKIE=__Host-vcs_session=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
   ```

2. Before the change, the listener has no public origin and refuses every
   request by session, whatever it carries:

   ```sh
   curl -sS "$URL/session" -H "Cookie: $COOKIE" -H 'Sec-Fetch-Site: same-origin'; echo
   ```

   ```text
   {"status":403,"title":"The request does not come from this listener's own pages","type":"https://vcon-server.com/problems/bad-origin"}
   ```

3. Add the key as the first line of the configuration. It is not in a
   table, so it must come before the first `[table]` line:

   ```sh
   sudo sed -i '1i public_origin = "https://vcon.example.com:8443"' $CONFIG
   ```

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
   <time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
   …
   ```

## Check it

A request as a page of the listener makes it now passes the origin check.
Its cookie names no session, so the answer is `401`, with the header that
removes the cookie from the browser:

```sh
curl -sS "$URL/session" -H "Cookie: $COOKIE" -H 'Sec-Fetch-Site: same-origin'; echo
curl -sS -o /dev/null -D - "$URL/session" -H "Cookie: $COOKIE" -H 'Sec-Fetch-Site: same-origin' | grep -i '^set-cookie' | tr -d '\r'
```

```text
{"status":401,"title":"A live session is needed","type":"https://vcon-server.com/problems/no-session"}
set-cookie: __Host-vcs_session=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0
```

The same request from another site, or from a script that sets no
`Sec-Fetch-Site`, is refused before the cookie is looked at:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/session" -H "Cookie: $COOKIE" -H 'Sec-Fetch-Site: cross-site'
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/session" -H "Cookie: $COOKIE"
```

```text
403
403
```

Signing out needs the page's `Origin`. Another origin is refused; the
listener's own passes, and the answer is again that of a cookie with no
session:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X POST "$URL/session/logout" -H "Cookie: $COOKIE" -H 'Origin: https://other.example.net'
curl -sS -o /dev/null -w '%{http_code}\n' -X POST "$URL/session/logout" -H "Cookie: $COOKIE" -H "Origin: $URL"
```

```text
403
401
```

A key and the cookie together are refused on every route, with a valid key
too. The key alone still works:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY_READ" -H "Cookie: $COOKIE"; echo
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/key" -H "Authorization: Bearer $KEY_READ"
```

```text
{"status":400,"title":"The request carries both a key and a session cookie","type":"https://vcon-server.com/problems/key-and-session"}
200
```

The cookie alone opens no route that takes a key:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Cookie: $COOKIE" -H "Origin: $URL"
```

```text
401
```

Each refusal above is counted in the admin
[audit log](@/docs/audit-logs.md) as `auth_failed` with no actor, one
record for each status and minute:

```sh
curl -sS "$URL/admin/audit?limit=1000" -H "Authorization: Bearer $KEY_OPS" \
  | jq -c 'select(.action == "auth_failed" and .actor == "" and .status != 401) | {action, status}' | sort -u
```

```text
{"action":"auth_failed","status":400}
{"action":"auth_failed","status":403}
```

Once a sign-in method exists, a session's own records name its user as
`user:<id>`: `session_start`, `session_end` and the counted
`session_read` ([audit log records](@/docs/audit-log-records.md)).

## With an operator listener

A server with an `[operator]` table has two listeners, and each has its
own public origin: `public_origin` for the address in `listen`, and
`operator.public_origin` for the address in `operator.listen`. The two
must have different hosts:

```toml
public_origin = "https://vcon.example.com"

[operator]
listen = "127.0.0.1:8444"
public_origin = "https://ops.example.com:8444"
```

A session of a tenant's user is served on the tenant listener only, and an
operator's on the operator listener only. A session that reaches the other
listener is refused with
[`wrong-listener`](@/problems/wrong-listener.md) and counted as
`wrong_listener` under its user.

## Go back to no sessions

Take the line out and restart. The listener then refuses every request by
session again, and sessions that were live are not served until the key is
back or they end:

```sh
sudo sed -i '/^public_origin = /d' $CONFIG
```

Restart, under systemd:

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
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/session" -H "Cookie: $COOKIE" -H 'Sec-Fetch-Site: same-origin'
```

```text
403
```

## What a request by session must carry

| Request | Cookie `__Host-vcs_session` | Where it comes from | CSRF token |
|---|---|---|---|
| `GET /session` | yes | `Sec-Fetch-Site: same-origin`; `Origin`, when sent, equal to the public origin | none: the answer hands it to the page |
| `POST /session/logout` | yes | `Origin` equal to the public origin | `X-CSRF-Token` |

- **The cookie** is `Secure`, `HttpOnly` and `SameSite=Strict`, with
  `Path=/` and no domain. The `__Host-` prefix has the browser refuse it
  from any other host and from plain HTTP.
- **No key:** a request that carries both an `Authorization` header and
  the cookie is refused with
  [`key-and-session`](@/problems/key-and-session.md) on every route of the
  server. A script uses a key; a browser uses a session.
- **The routes that take a key take no session yet.** A request with the
  cookie alone is `401` on them, as any request with no key is.
- **The limits:** a session ends when it has not been seen for 15 minutes,
  and 8 hours after it started whatever was seen. A [tenant](@/docs/glossary.md#tenant)'s administrator
  may set shorter limits for the tenant, `session.idle_seconds` and
  `session.absolute_seconds`
  ([administer a tenant with a key](@/docs/tenant-administration.md)); a
  session takes the limits as they are when it starts.
- **Ended at once:** a grant or removal of a role, or the deactivation of
  the user, ends every session of that user. A change of a tenant's [role
  cap](@/docs/glossary.md#role), or the removal of the tenant, ends every session in the tenant.

## When a step fails

- **`403`, [`bad-origin`](@/problems/bad-origin.md), after the restart:**
  the value of `public_origin` is not the origin the request names. Compare
  it with the browser's address bar, character by character: scheme, host
  in lower case, port unless it is 443, nothing after. Behind a reverse
  proxy it is the proxy's public address, and the proxy must pass `Origin`
  and `Sec-Fetch-Site` without change.
- **`401`, [`no-session`](@/problems/no-session.md):** the origin check
  passed and the cookie names no live session. With no sign-in method that
  is every cookie.
- **`403`, [`bad-csrf`](@/problems/bad-csrf.md):** the session is live and
  the `X-CSRF-Token` header is missing or wrong. Ask `GET /session` for
  the token.
- **`400`, [`key-and-session`](@/problems/key-and-session.md):** the
  request has an `Authorization` header and the session cookie. Send one.
- **`vcon-server: configuration: public_origin: … is not an origin`:** the
  value has a path, a `/` at the end, `http://`, an upper-case letter or
  no scheme. Write `https://`, the host and the port alone.
- **`` vcon-server: configuration: operator.public_origin: … has the host of
  `public_origin` ``:** the two listeners' origins name one host. Give the
  operator listener a host name of its own.
- **`` unknown field `public_origin`, expected one of ... ``:** the line is
  under a `[table]`, whose keys the message lists. Move it above the first
  table, or, for the operator listener's, into `[operator]`.
- **The key seems to be ignored:** the line is under `[operator]`, where it
  is the operator listener's origin. Move it above the first table.
- **`duplicate key`:** the line is there twice. Take one out.

## Clean up

Revoke the two keys this page made:

```sh
for id in $(sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label == "origin-ops" or .label == "origin-read") | .id'); do
  sudo -u vcon vcon-server key revoke "$id" --config $CONFIG
done
unset CURL_CA_BUNDLE
```

## Next

- [Add users and memberships](@/docs/users-and-memberships.md): the other half of the preparation.
- [Use keys and scopes](@/docs/keys-and-scopes.md): what works today.
