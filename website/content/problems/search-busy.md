+++
title = "search-busy"
template = "problem.html"
[extra]
status = 503
problem_title = "Too many searches are running"
areas = ["read", "mcp"]
needs = "a server with search turned on, and a large vCon to search in"
before = '''
try_with '\n[search]\nenabled = true\nper_key_per_minute = 600\nper_tenant_per_minute = 6000\n'
jq -n '{vcon: "0.5.0", uuid: "01a0c3f2-7b1e-8d4a-9c21-5e7f0a1b2c61", created_at: "2026-12-27T12:00:00Z", parties: [], subject: ("word " * 2000000)}' > large.vcon
curl -sS -f -o /dev/null "$URL/vcons" -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @large.vcon
'''
after = '''
put_back
rm large.vcon answer-*
'''
+++

## What happened {#when}

To search, the server opens and reads each [vCon](@/docs/glossary.md#vcon), and that is much work. So a [tenant](@/docs/glossary.md#tenant) runs one
search at a time, and the whole server two, unless the operator set another number. One was
running when this one came. It did not run.

`POST /legal/person-find`, which finds the vCons of a person, has its own count. Such a search is
many calls and keeps its turn to its end: one for a tenant, two for the server.

This starts 8 searches together and prints the first refusal:

```sh
SEARCH=$(jq -n --arg since "$(date -u -d yesterday +%Y-%m-%dT%H:%M:%SZ)" '{text: "order 4417", since: $since}')
curl -sS --parallel --parallel-immediate -o 'answer-#1' "$URL/vcons/search?[1-8]" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -d "$SEARCH"
cat answer-* | jq -s 'map(select(.status == 503)) | .[0]'
```

```text
{
  "status": 503,
  "title": "Too many searches are running",
  "type": "https://vcon-server.com/problems/search-busy"
}
```

## What to do {#what-to-do}

1. Wait until the other search has answered, and send yours again. A search takes at most 5
   seconds, unless the operator set `search.max_seconds`. A search for a person can take an hour:
   `vcon-client person find --retry-for 3600` waits for its turn that long.
2. Let your program send one search after the other.
3. If the searches come from another tenant, the operator can raise `search.concurrent`, which
   does not count for `/legal/person-find`. More than one at a time for one tenant is not possible.

## How to see that it is repaired

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/search" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -d "$SEARCH"
```

```text
200
```

## Can I send the request again?

Yes, after a few seconds.

## Related

- [`search-limited`](@/problems/search-limited.md): too many searches in a minute.
- [Search text](@/docs/search-text.md)
