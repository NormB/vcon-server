+++
title = "bad-setting"
template = "problem.html"
[extra]
status = 422
problem_title = "A setting's name or value is not one a tenant may set"
areas = ["admin"]
+++

## What happened {#when}

The administrator of a [tenant](@/docs/glossary.md#tenant) sent a change of its settings, and one name or one value is not
possible. Nothing was changed, also not the settings that were right.

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"session.idle_seconds": 5}' | jq .
```

```text
{
  "status": 422,
  "title": "A setting's name or value is not one a tenant may set",
  "type": "https://vcon-server.com/problems/bad-setting"
}
```

## Check these, in this order {#what-to-do}

### 1. The name

This prints every name there is:

```sh
curl -sS "$URL/tenant/settings" -H "Authorization: Bearer $KEY" | jq -r 'keys[]' | grep session
```

```text
session.absolute_seconds
session.idle_seconds
```

### 2. The value

| Setting | Value |
|---|---|
| `consent_required` and those of masking | `true` or `false`, without quotes |
| `session.idle_seconds` | 60 to 900 |
| `session.absolute_seconds` | 300 to 28800, and not less than `session.idle_seconds` |
| `analysis_sources`, `voice_metadata`, `url_fetch` | `"off"` or `"require"` |
| `unversioned_vcons`, `unlisted_members` | `"refuse"` or `"accept"` |
| `encrypted_vcons` | `"auto"`, `"accept"` or `"refuse"` |
| `live_retention` | `"off"`, or a time such as `"7y"`, `"18m"` or `"90d"` |

To put a setting back to what it was at first, send `null`.

### 3. The form

The body is one JSON object, `{"name": value}`.

## How to see that it is repaired

```sh
curl -sS -X PUT "$URL/tenant/settings" -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"session.idle_seconds": 600}' | jq '."session.idle_seconds"'
```

```text
600
```

## Can I send the request again?

Yes, with the right name and value.

## Related

- [Change settings](@/docs/tenant-administration.md#change-settings)
