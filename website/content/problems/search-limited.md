+++
title = "search-limited"
template = "problem.html"
[extra]
status = 429
problem_title = "Too many searches from this key or tenant"
areas = ["read", "mcp"]
needs = "a server with search turned on, that allows 2 searches a minute"
before = '''
try_with '\n[search]\nenabled = true\nper_key_per_minute = 2\n'
'''
after = '''
put_back
'''
+++

## What happened {#when}

A key can make 6 searches in a minute, and all keys of a [tenant](@/docs/glossary.md#tenant) together 30, unless the operator
set other numbers. This search was one too many. It did not run.

Here the server allows 2, and this is the third:

```sh
SEARCH=$(jq -n --arg since "$(date -u -d yesterday +%Y-%m-%dT%H:%M:%SZ)" '{text: "order 4417", since: $since}')
for try in 1 2 3; do
  curl -sS -D headers.txt "$URL/vcons/search" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
    -d "$SEARCH" > answer.json
done
grep -i '^retry-after' headers.txt; jq . answer.json
```

```text
retry-after: <seconds>
{
  "status": 429,
  "title": "Too many searches from this key or tenant",
  "type": "https://vcon-server.com/problems/search-limited"
}
```

## Check these, in this order {#what-to-do}

1. **Wait** as many seconds as `Retry-After` says. Over [MCP](@/docs/glossary.md#mcp) there is no such header: wait a
   minute.
2. **Search less often.** One search with a longer time range and a larger `scan` reads more
   [vCons](@/docs/glossary.md#vcon) than many small ones: see [search text](@/docs/search-text.md#search).
3. **Look at who else searches.** If your key made only a few, other keys of the tenant used up
   its 30. `GET /audit` shows them.
4. **If you need more,** the operator raises `per_key_per_minute` or `per_tenant_per_minute`
   under `[search]` and restarts the server.

## How to see that it is repaired

After the wait, the search answers `200`:

<!-- docs-test: skip it waits for up to a minute -->
```sh
sleep "$(grep -i '^retry-after' headers.txt | tr -dc '0-9')"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/search" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d "$SEARCH"
```

## Can I send the request again?

Yes, after the wait. Earlier it gets the same answer.

## Related

- [`search-busy`](@/problems/search-busy.md): another search is running right now.
- [The limits of search](@/docs/search-text.md#limits)
