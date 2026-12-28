+++
title = "wrong-listener"
template = "problem.html"
[extra]
status = 403
problem_title = "This listener does not serve this kind of key"
areas = ["access"]
needs = "a server with a second port for operators, <code>operator.listen = \"127.0.0.1:8444\"</code>"
before = '''
try_with '\n[operator]\nlisten = "127.0.0.1:8444"\n'
'''
after = '''
put_back
'''
+++

## What happened {#when}

This server has two ports: one for the keys of [tenants](@/docs/glossary.md#tenant) and one for the keys of
operators. The key is good, and the request went to the other port. Nothing was
read or changed.

Here the key of an operator is sent to the port for tenants:

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" | jq .
```

```text
{
  "status": 403,
  "title": "This listener does not serve this kind of key",
  "type": "https://vcon-server.com/problems/wrong-listener"
}
```

## What to do {#what-to-do}

Send the request to the other port. The operator of the server finds both
addresses in the configuration: `listen` is for tenants, and `listen` in the part
`[operator]` is for operators.

```sh
sudo grep -E '^(\[operator\]|listen)' $CONFIG
```

```text
listen = "0.0.0.0:8443"
[operator]
listen = "127.0.0.1:8444"
```

An address that begins with `127.0.0.1` can only be reached on the server itself.

If you do not know which kind of key you have, ask the port that you did not try.
`"tenant": null` is the key of an operator:

```sh
curl -sS https://vcon.example.com:8444/key -H "Authorization: Bearer $OPS" | jq -c '{scopes, tenant}'
```

```text
{"scopes":["admin"],"tenant":null}
```

Programs that this often concerns: a health check or Prometheus with the key of
an operator, and scripts for `/admin/`.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' https://vcon.example.com:8444/admin/tenants -H "Authorization: Bearer $OPS"
```

```text
200
```

## Can I send the request again?

Yes, to the other port. Each refusal is counted in the audit log.

## Related

- [The operator listener](@/docs/operator-listener.md)
- [`forbidden`](@/problems/forbidden.md)
