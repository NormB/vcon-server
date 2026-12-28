+++
title = "Store your first vCon"
description = "Write one small vCon, store it on your server and read it back. Then see the answers a program meets later: the same vCon twice, a changed one, a key that may not, and a deleted one."
weight = 12

[extra]
group = "start"
recording_law = true
+++

A [vCon](@/docs/glossary.md#vcon) is one JSON file that holds one conversation. On
this page you store one on your server and read it back. The second half shows the
answers that a program meets later.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), and a shell on
the same machine. Stay in one folder: the page writes its files there. Tell this shell where the server is, and which certificate `curl` is
to trust:

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
```

Leave out the second line if your certificate comes from a public authority. In this
shell, `curl` now trusts that one certificate and no other. A new shell is as before.

Then make two keys for this page. One may only store, the other may only read:

```sh
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
WRITER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" \
  --scope write --label first-vcon-writer --config $CONFIG | jq -r .token)
READER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" \
  --scope read --label first-vcon-reader --config $CONFIG | jq -r .token)
echo "${#WRITER} ${#READER}"
```

```text
64 64
```

Each key is 64 characters long. A `0` means that a command failed: see
[when a step fails](#when-a-step-fails).

## 1. Write the file

This is a whole vCon. A customer writes one message to a shop:

```sh
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a2b7e8-bb00-83a7-bb82-041452eb905f",
  "created_at": "2026-12-27T14:30:12Z",
  "parties": [{"tel": "+15555550101"}, {"mailto": "help@example.com"}],
  "sessions": [{"start": "2026-12-27T14:28:05Z", "parties": [0, 1], "dialog": [0]}],
  "dialog": [
    {"type": "text", "start": "2026-12-27T14:28:05Z", "parties": 0,
     "mediatype": "text/plain", "encoding": "none", "body": "Has my order been sent?"}
  ]
}
EOF
ID=$(jq -r .uuid call.vcon)
```

`ID` now holds the `uuid` of this vCon, which is its name on the server.
[What a vCon is](@/docs/what-a-vcon-is.md) explains the file line by line.

## 2. Store it

Send it with the key that may write. `-i` shows the headers of the answer:

```sh
curl -sS -i "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" \
  --data-binary @call.vcon
```

```text
HTTP/2 201
location: /vcons/01a2b7e8-bb00-83a7-bb82-041452eb905f
etag: "<version>"
content-length: 0
date: <date>
```

`201` means stored. `location` is where to read it. `etag` is the id of this stored
version; you need it when you replace the vCon later.

## 3. Read it back

Use the key that may read, and take the message out with `jq`:

```sh
curl -sS "$URL/vcons/$ID" \
  -H "Authorization: Bearer $READER" | jq -r '.dialog[0].body'
```

```text
Has my order been sent?
```

The server keeps the file on its disk only in encrypted form, and gives it back
exactly as you sent it, byte for byte. Check that:

```sh
curl -sS "$URL/vcons/$ID" \
  -H "Authorization: Bearer $READER" -o read.vcon
cmp read.vcon call.vcon && echo "the same bytes"
```

```text
the same bytes
```

That is all a client needs: one request to store, one to read. The rest of this page
shows what else can come back.

## Send the same vCon again

A program that did not get an answer sends its vCon again. That is safe. The same bytes
answer `200` and the same `etag`, and nothing is stored twice:

```sh
curl -sS -i "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" \
  --data-binary @call.vcon
```

```text
HTTP/2 200
etag: "<version>"
content-length: 0
date: <date>
```

## Send other content under the same uuid

The `uuid` is the name of the vCon, and it can be used once. Other content under the
same uuid is refused:

```sh
sed 's/my order/my parcel/' call.vcon > changed.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" --data-binary @changed.vcon | jq .
```

```text
{
  "status": 409,
  "title": "Another vCon holds the uuid",
  "type": "https://vcon-server.com/problems/conflict"
}
```

Every error of the server looks like this, and `type` is the address of a page that
says what to do. To change a stored vCon on purpose,
[replace it](@/docs/producers.md#updating-a-vcon).

## Store one that follows the rules only in part

The format has rules, and it has advice. A vCon that breaks a rule is refused. One that
leaves out an advice is stored, and the answer says which. Here a party has a `name`,
and nothing says how that name was checked. It is another vCon, so it gets another uuid, with
`0002` at the end:

```sh
ID2=${ID%????}0002
sed -e 's/{"tel": "+15555550101"}/{"tel": "+15555550101", "name": "Ana Example"}/' \
  -e "s/$ID/$ID2/" call.vcon > named.vcon
curl -sS "$URL/vcons" -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" --data-binary @named.vcon | jq .
```

```text
{
  "warnings": [
    {
      "detail": "validation SHOULD be provided when name is.",
      "draft": "draft-ietf-vcon-vcon-core-05",
      "pointer": "/parties/0/validation",
      "rule": "4.4.7-should-validation"
    }
  ]
}
```

It is stored. [Read the warnings](@/docs/producers.md#read-the-warnings) says what to
do with them.

## Use a key that may not

A key can do what its [scopes](@/docs/glossary.md#scope) allow and nothing else. The key
that may write cannot read, so somebody who steals it from a recorder cannot read one
conversation:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' \
  "$URL/vcons/$ID" -H "Authorization: Bearer $WRITER"
```

```text
403
```

Without a key, or with one the server does not know, the answer is `401`:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons"
```

```text
401
```

## See what is stored

The newest comes first, and at most 100 at a time:

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $READER" | jq .
```

```text
{
  "next": null,
  "vcons": [
    {
      "stored_at": "<time>",
      "updated_at": "<time>",
      "uuid": "01a2b7e8-bb00-83a7-bb82-041452eb0002",
      "version": "<version>"
    },
    {
      "stored_at": "<time>",
      "updated_at": "<time>",
      "uuid": "01a2b7e8-bb00-83a7-bb82-041452eb905f",
      "version": "<version>"
    }
  ]
}
```

The list has no content, only ids and times. [Listing](@/docs/http-api.md#listing) shows
how to get the next page and how to ask for a time span.

## Delete them

Deleting needs a key of its own:

```sh
DELETER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" \
  --scope delete --label first-vcon-deleter --config $CONFIG | jq -r .token)
for id in "$ID" "$ID2"; do
  curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/vcons/$id" \
    -H "Authorization: Bearer $DELETER"
done
```

```text
204
204
```

Nobody can read it now:

```sh
curl -sS "$URL/vcons/$ID" \
  -H "Authorization: Bearer $READER" | jq .
```

```text
{
  "status": 410,
  "title": "The vCon was deleted or purged",
  "type": "https://vcon-server.com/problems/gone"
}
```

The list is empty again:

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $READER" | jq -c .
```

```text
{"next":null,"vcons":[]}
```

Two things to know:

- **A deleted uuid is used up.** If you send the same file again, the answer is `410` too.
- **The content is not gone yet.** The server keeps it, hidden, until the tenant's
  [retention period](@/docs/glossary.md#retention-period) is over, and then erases it. Until
  then, a key with the scope `legal` can bring it back. See
  [retention and legal holds](@/docs/retention-and-holds.md).

## Make a uuid for the next one {#write-a-vcon}

Each vCon needs a new uuid. The format asks for a version 8 uuid: the time in
milliseconds first, then 12 random bits, then a part that is always the same for one
machine, made from its name. This function for `bash` prints one:

```bash
uuid_v8() {
  local h u
  h=$(printf %s "$HOSTNAME" | sha1sum | cut -c1-16)
  u=$(printf '%012x8%03x%016x' "$(date +%s%3N)" $((RANDOM % 4096)) \
    $(((16#$h >> 2) & 0x3fffffffffffffff | 0x8000000000000000)))
  echo "${u:0:8}-${u:8:4}-${u:12:4}-${u:16:4}-${u:20:12}"
}
```

Put a new one into your file, and look at it:

```sh
jq --arg id "$(uuid_v8)" '.uuid = $id' call.vcon > next.vcon
jq -r .uuid next.vcon
```

```text
<uuid>
```

You can store `next.vcon` as in step 2, with `@next.vcon` in place of `@call.vcon`. For other
languages, see
[make a version 8 uuid](@/docs/producers.md#make-a-version-8-uuid).

## When a step fails

| What you see | What to do |
|---|---|
| `curl: (3)`, or `curl: (60)` in a new shell | This shell lacks the variables. Run both blocks of [before you start](#before-you-start) again, and `ID=$(jq -r .uuid call.vcon)` |
| `error encountered when reading a file`, or `No such file or directory` | You are in another folder than in step 1. An answer `422` can come from the same mistake |
| `curl: (6)`, `(7)` or `(60)`, or an answer `503` | The request did not get through. See [when a request fails](@/docs/getting-started.md#when-a-request-fails) |
| `401` where this page shows another number | The variable with the key is empty, or this is a new shell. `echo "${#WRITER}"` must print `64`. If not, make the keys again |
| `0 0` in place of `64 64` | `echo "$TENANT"` prints nothing: no tenant is called `acme`. `sudo -u vcon vcon-server tenant list --config $CONFIG` shows the names. Use yours, or [make the tenant](@/docs/getting-started.md#make-the-first-tenant-and-its-keys) |
| `410` at the first store | You have done this page before, and the uuid is used up. [Make a new one](#write-a-vcon). Then run `mv next.vcon call.vcon` and `ID=$(jq -r .uuid call.vcon)`, and go on with step 2 |
| `415` | The header `Content-Type: application/vcon` is missing |
| `422` | The file is not a vCon the server can take. `type` in the answer is the address of the page about this fault |

## Clean up

The keys were for this page. Revoke every one that is still valid:

```sh
sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG \
  | jq -r 'select(.revoked_at == null and (.label | startswith("first-vcon-"))) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $READER"
unset CURL_CA_BUNDLE
```

```text
401
```

`401` means that the key is no longer valid. With `200` it still is.

## Next

- [Send vCons from a program](@/docs/producers.md): a small script that sends a whole
  folder and does the right thing after each answer.
- [What a vCon is](@/docs/what-a-vcon-is.md): each part of the file, and what "signed" and
  "encrypted" mean.
- [Use keys and scopes](@/docs/keys-and-scopes.md): which key to give to whom.
