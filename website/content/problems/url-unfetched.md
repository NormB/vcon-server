+++
title = "url-unfetched"
template = "problem.html"
[extra]
status = 422
problem_title = "A file the vCon refers to could not be fetched"
areas = ["content"]
needs = "a tenant whose files at a url are checked, <code>url_fetch = require</code>, on a server that has no list of allowed hosts"
before = '''
settings '{"url_fetch": "require"}'
'''
after = '''
settings '{"url_fetch": null}'
'''
+++

## What happened {#when}

The [vCon](@/docs/glossary.md#vcon) names a file by its address, for example a recording. Your [tenant](@/docs/glossary.md#tenant) has the rule that the
server gets each such file once and compares it with its hash. It could not get this one. Nothing
was stored.

```sh
cat > call.vcon <<EOF
{
  "vcon": "0.5.0",
  "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c5e",
  "created_at": "2026-12-27T12:00:00Z",
  "parties": [{"tel": "+15555550100"}],
  "sessions": [{"start": "2026-12-27T12:00:00Z", "parties": [0], "dialog": [0]}],
  "dialog": [{"type": "recording", "start": "2026-12-27T12:00:00Z", "parties": [0], "mediatype": "audio/ogg",
              "url": "https://files.example.com/call.ogg", "content_hash": "sha512-$(printf 'the recording' | openssl dgst -sha512 -binary | openssl base64 -A | tr '+/' '-_' | tr -d '=')"}]
}
EOF
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon | jq .
```

```text
{
  "detail": "The tenant's setting url_fetch is require, and the file at this url was not fetched: its host is not in url_fetch.hosts.",
  "pointer": "/dialog/0/url",
  "status": 422,
  "title": "A file the vCon refers to could not be fetched",
  "type": "https://vcon-server.com/problems/url-unfetched"
}
```

`pointer` says which file. The answer does not repeat the address, because an address can hold a
password.

## Check these, in this order {#what-to-do}

The end of `detail` says which it is.

| `detail` ends with | What to do |
|---|---|
| `its host is not in url_fetch.hosts` | The operator adds the host to the configuration and restarts the server: `hosts = ["files.example.com"]` under `[url_fetch]`. With an empty list the server gets nothing |
| `the answer's status was 404, not 200` | Put the file there **before** you send the vCon. With `401` or `403`, the file needs a password, and the server has none |
| `the connection, TLS or HTTP failed` | Try it on the server: `curl -sSI <address>`. The certificate must be of an authority that the system knows |
| `the url is not an https URL with a host` | Write the whole address, with `https://` |
| `its host has no address` | Correct the name of the host |
| `… an address that is not public` | The server gets files only from public addresses, so not from `10.…`, `192.168.…` or itself. Put the file on a public host, or into the vCon |
| `a redirect went to another host …` | Write the last address into the vCon |
| `the file is larger than …`, `the fetch took longer than …` | The operator raises `max_bytes` or `timeout_seconds` |
| `… more files than url_fetch.max_files` | The operator raises it, or you send several vCons |

If your tenant does not need the check, its administrator turns it off:

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"url_fetch": "off"}' | jq -r .url_fetch
```

```text
off
```

The server then stores the address and the hash, and nobody has compared them.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @call.vcon
```

```text
201
```

## Can I send the request again?

Yes. If the host was only down for a moment, the same request works later.

## Related

- [Files at a url](@/docs/configuration.md#files-at-a-url): every setting.
- [`bad-content`](@/problems/bad-content.md): the file is there, and its hash is another.
