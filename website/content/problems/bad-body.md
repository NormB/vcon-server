+++
title = "bad-body"
template = "problem.html"
[extra]
status = 400
problem_title = "The body could not be read"
areas = ["store"]
+++

## What happened {#when}

The connection broke while the server was reading what you sent, or the parts of the
request were not put together as HTTP wants it. Nothing was stored. The program that
sent it often does not even see this answer, because its connection is gone; you find
it in the log of the server.

Here a request announces a part and gives no valid length for it:

```sh
{ printf 'POST /vcons HTTP/1.1\r\nHost: vcon.example.com\r\nAuthorization: Bearer %s\r\nTransfer-Encoding: chunked\r\n\r\nnot-a-length\r\n' "$KEY"; sleep 2; } \
  | openssl s_client -quiet -connect vcon.example.com:8443 -servername vcon.example.com -CAfile "$CURL_CA_BUNDLE" 2>/dev/null \
  | sed -n '$p' | jq .
```

```text
{
  "status": 400,
  "title": "The body could not be read",
  "type": "https://vcon-server.com/problems/bad-body"
}
```

## Check these, in this order {#what-to-do}

### 1. It happened once

Networks break. Send the request again.

### 2. It happens with every large request

Something between the two ends the connection: a proxy, a load balancer or a
firewall with a time limit or a size limit. Send the same [vCon](@/docs/glossary.md#vcon) directly from the
server to itself. If that works, look at what is between:

```sh
printf '%s' '{"vcon": "0.5.0", "uuid": "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c1f", "created_at": "2026-12-27T12:00:00Z", "parties": []}' > call.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/vcon" --data-binary @call.vcon
```

```text
201
```

### 3. It happens with your own program only

The program ends or gives up before it has sent everything, or it writes the HTTP
request by hand. Use an HTTP library, and send the content with its length.

## Can I send the request again?

Yes. The request was not carried out, and storing the same bytes twice is safe.

## Related

- [`timeout`](@/problems/timeout.md)
- [The log of the server](@/docs/operations.md#logs)
