+++
title = "no-route"
template = "problem.html"
[extra]
status = 404
problem_title = "No route serves the path"
areas = ["access", "read"]
+++

## What happened {#when}

The server has nothing at this address. The path is misspelled, or it belongs to a
function that is turned off on this server. No key was looked at.

Here an `s` is missing:

```sh
curl -sS "$URL/vcon" -H "Authorization: Bearer $KEY" | jq .
```

```text
{
  "status": 404,
  "title": "No route serves the path",
  "type": "https://vcon-server.com/problems/no-route"
}
```

If the address is right and the [vCon](@/docs/glossary.md#vcon) does not exist, the answer is
[`not-found`](@/problems/not-found.md) instead.

## Check these, in this order {#what-to-do}

### 1. The path is misspelled

The server tells you all paths that it has:

```sh
curl -sS "$URL/openapi.json" -H "Authorization: Bearer $KEY" | jq -r '.paths | keys[]' | grep vcons
```

```text
/legal/vcons/{uuid}
…
/vcons
/vcons/search
/vcons/{uuid}
…
```

[HTTP API](@/docs/http-api.md) explains each one.

### 2. The base address has a path in it

The setting `url` of a client is the address of the server alone, such as
`https://vcon.example.com:8443`, without `/vcons` and without a `/` at the end.

### 3. The function is turned off

`POST /vcons/search` needs `search.enabled = true` in the configuration, and
`GET /admin/inventory` needs `fleet.inventory = true`. See
[search vCon text](@/docs/search-text.md) and [fleet](@/docs/fleet.md).

```sh
sudo grep -A1 -E '^\[(search|fleet)\]' $CONFIG || echo "both are off"
```

```text
both are off
```

## Can I send the request again?

Yes, but to the right address: this one gives the same answer each time. Nothing
was changed or recorded.

## Related

- [HTTP API](@/docs/http-api.md)
- [`method-not-allowed`](@/problems/method-not-allowed.md)
