+++
title = "Use a server from another machine"
description = "Store a folder of vCon files on your server from any Linux machine with one command, go on after an error, read them back, and compare your files with the server's."
weight = 19

[extra]
group = "how-to"
recording_law = true
+++

`vcon-client` is a small program for the machine that has the vCon files. This command stores a
whole folder of them on your server:

<!-- page-test: skip shown again below, as a step -->
```sh
vcon-client --client ~/.config/vcon-client/client.toml store calls
```

It tries again when the network fails, and goes on after a file that the server refuses. The same
program reads vCons back, lists them, checks them before you send them, and compares your files
with what the server has. The machine needs no server and no special rights.

It works with this server only, and not with the [Conserver](@/docs/glossary.md#conserver), which has another API. It has
no command that deletes or replaces a vCon.

## Before you start

- **The program.** [Install the client](@/docs/install.md#install-the-client) on this machine. You
  also need `jq` for the examples.
- **A server that this machine reaches** by the name in its certificate.
  [Getting started](@/docs/getting-started.md) sets one up.
- **A key** with the [scopes](@/docs/glossary.md#scope) `write`, to store, and `read`, to read and compare. Make it on the
  server's host:

  <!-- page-test: skip runs on the server's host -->
  ```sh
  CONFIG=/etc/vcon-server/vcon-server.toml
  TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
    | jq -r 'select(.name == "acme") | .id')
  sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read \
    --label client-1 --config $CONFIG | jq -r .token
  ```

- **The server's certificate file,** if this machine does not trust it already. Copy
  `/usr/local/share/vcon-server/ca.pem` from the server to the same place here.

## Say where the server is

Put the key into a file that only you can read. Make the file first, and then paste the key into
it with an editor:

```sh
install -d -m 0700 ~/.config/vcon-client
touch ~/.config/vcon-client/client.token
chmod 600 ~/.config/vcon-client/client.token
```

Then write the client file. It says where the server is, where the key is, and which certificate
to trust:

```sh
cat > ~/.config/vcon-client/client.toml <<EOF
url = "https://vcon.example.com:8443"
key_file = "$HOME/.config/vcon-client/client.token"
ca = "/usr/local/share/vcon-server/ca.pem"
EOF
```

The address starts with `https`, also
for a server on this machine: `http://` is always refused. Leave out the line `ca` if the
certificate comes from a public authority. The terminal program
[`vcon-server tui`](@/docs/tui.md) and
[`vcon-server mcp`](@/docs/command-line.md#mcp-for-an-ai-agent) read the same file.
[More settings](#settings) are below.

## Store a folder

Make a folder with two small vCons, or use your own files:

```sh
mkdir calls
cat > calls/one.vcon <<'END'
{"vcon": "0.5.0", "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
 "created_at": "2026-10-23T00:00:00Z", "parties": [{"tel": "tel:+12025550142"}]}
END
sed 's/bc46/bc47/' calls/one.vcon > calls/two.vcon
```

Store them. `--journal` keeps a list of what the server has confirmed:

```sh
vcon-client --client ~/.config/vcon-client/client.toml \
  store calls --journal calls.journal 2> report.json | jq -r .result
jq -c '{result, stored, refused}' report.json
```

```text
stored
stored
{"result":"ok","stored":2,"refused":0}
```

There is one line for each vCon, on standard output. The last line of standard error is the
report. Each is a JSON object. Every command answers this way, but `get`, which writes the vCon
itself.

Of a folder, `store` takes the files that end in `.vcon`, `.json`, `.vcon.gz` or `.json.gz`. It
does not go into subfolders, and it counts everything else as `ignored`. You can also name files,
or `-` for standard input. A vCon that the server refuses does not stop the others.

## Go on after an error

Run the same command again. Nothing is stored twice, also when the first answer was lost on the
way. The report holds the command for you, as `run_again`:

```sh
vcon-client --client ~/.config/vcon-client/client.toml \
  store calls --journal calls.journal | jq -r .result
```

```text
in-journal
in-journal
```

The journal says what is done, so the second run sends only the rest. It is a text file with the
SHA-256, the uuid, the version and the file name of each vCon. A file that you change is sent
again. Without a journal, a second run sends every file, and the result is the same. Use one
journal for each server and tenant, and one run at a time.

While the server is busy or does not answer, the program tries each request again for up to 60
seconds. `--retry-for` sets another time. It waits as long as the server's `Retry-After` says. If
the server asks for more than those 60 seconds, the program ends at once and says how long to
wait. One try takes 60 seconds at most (`--timeout`). When it begins to repeat, the program says
so and why, in one line on standard error. If the address is wrong, stop it with Ctrl-C.

## List and read

```sh
vcon-client --client ~/.config/vcon-client/client.toml list 2>/dev/null | jq -r .uuid | sort
vcon-client --client ~/.config/vcon-client/client.toml \
  get 01a07da8-c2bb-83e5-b9a2-279e0d16bc46 --out copy.vcon 2>/dev/null
cmp copy.vcon calls/one.vcon && echo the same bytes
```

```text
01a07da8-c2bb-83e5-b9a2-279e0d16bc46
01a07da8-c2bb-83e5-b9a2-279e0d16bc47
the same bytes
```

If your tenant holds other vCons, they are in the list too. `list` goes through every page,
newest first. `--since` and `--until` bound
the time a vCon was first stored; `--max` stops early, and `--cursor` goes on
with the `next` of that run's report. `get` never writes over a file, and
makes one that only you can read. Without `--out`, a terminal is sent only
plain text: a gzipped vCon needs `--out` or a program that reads it.
`get --masked` reads the [masked view](@/docs/http-api.md#masked-view). For a tenant that requires
[consent](@/docs/http-api.md#reading-under-consent), give `--purpose` with `get`
and, since 0.7.3, with `list`, which then names only the vCons whose [consent
record](@/docs/glossary.md#consent-record) lists that purpose.

## Check a vCon before you send it

`check` needs no network and no key. It holds each file to
[the rules of the server](@/docs/storing-vcons.md#what-is-checked), and answers in the server's
words:

```sh
vcon-client check calls/one.vcon | jq -c '{result, form, syntax}'
```

```text
{"result":"ok","form":"unsigned","syntax":"0.5.0"}
```

The rules are those of the program's own release; an older or a newer server can
have others. `check` cannot know what only the server knows: whether the uuid is taken, the
tenant's settings, and the keys the server trusts. When the server or the
tenant is set to take more, say so with `--supports <extension>`,
`--allow unversioned` or `--allow unlisted-members`.

## Compare

Does the server still have exactly what you sent? `verify` compares byte for byte:

```sh
vcon-client --client ~/.config/vcon-client/client.toml \
  verify calls --server --journal calls.journal | jq -r .result
```

```text
same
same
```

| Compared with | Proves | Does not prove |
|---|---|---|
| `--journal`, with no network | Your file holds the bytes that the server confirmed. | That the server still has them. The journal is a plain file: whoever can write to it can change it. |
| `--server` | The server returned these very bytes, for this uuid, now. With `--journal`: under the version that was stored then. | Who made the vCon, when it was stored, or that it will stay. |

| `result` | Means |
|---|---|
| `same` | Equal, byte for byte. |
| `differs` | The server has other bytes for the uuid: your file was changed, or the vCon was replaced, redacted or had [a party erased](@/docs/erase-party.md). Which, `verify` cannot say. |
| `replaced` | The bytes are equal, but the version is not the one in the journal: the vCon was replaced meanwhile. |
| `missing` | The server has no such vCon, or it was deleted. |
| `damaged` | The stored vCon was changed on the server's disk, and the server refuses to return it. |
| `not-proven` | The consent record does not allow this read, or the server's vCon is longer than `--max-size`. A masked view is never compared. |
| `not-in-journal` | The journal does not have these bytes. With `--server` too, the server has them, and nothing says that they are what was stored then. |
| `not-a-vcon` | Your file breaks a rule of `check` or inflates past `--max-inflated`, so there is no uuid to ask for. A file past the [limits on signatures and recipients](@/docs/configuration.md#fixed-limits) is compared all the same, since a server may hold it from before those limits; release 0.7.3 answered `not-a-vcon` for it. |
| `refused` | Your file is longer than `--max-size`. |
| `unreadable` | Your file could not be read. |

A signature is not verified, and nothing is decrypted. For a signed or an
[encrypted vCon](@/docs/glossary.md#encrypted-vcon), `not_checked` in the line says so: equal bytes hold the same
signature, whoever made it. So the client does not look at a `crit` parameter
either; the server does, where it checks signatures or has the tenant's key.

## Find a person

A person asks what you hold about them, or asks you to erase it. This goes through every vCon the
server keeps, also the replaced and the deleted ones and those without consent. It lists each one
that has a number, an address or a name of the person, and says what it could not read. It
changes nothing.

It needs a key with the [scope](@/docs/glossary.md#scope) `legal`. Put that key into a file of its
own, as above. Write who you look for into a file too. **Do not put a number on the command
line:** other users of the machine can see it there, and the shell keeps it.

<!-- page-test: skip needs a key with the scope legal -->
```sh
(umask 077; cat > person.json <<'END'
{"tel": ["+15555550101"], "mailto": ["caller@example.com"], "name": ["Caller Example"],
 "country": "1"}
END
)
vcon-client --client ~/.config/vcon-client/client.toml --key-file ~/.config/vcon-client/legal.token \
  person find --person person.json --out found.jsonl
```

Write each number with `+` and its country code. `country` is the country of the numbers that are
stored without one: **all** of them are then read as numbers of that country, and a match is
`certain`. Leave it out if your calls come from several countries. Give every number and address
that you know of the person, and an old name or another spelling as well.

The list has one line for each version, and says how sure the match is:

| `match` | Do |
|---|---|
| `certain` | It is the same address, or the same number, and one of the two numbers has its country code. |
| `possible` | Read the vCon and decide: it can be another person. It is a number without its country code, an extension, a SIP account at another provider, or the same name. |
| `mentioned` | The person is no party, but a text, a transcript or an attachment names them. |

[The HTTP API](@/docs/http-api.md#find-a-person) explains each member of a line. Then
[erase the person](@/docs/erase-party.md) from each vCon.

The last line of the list, and the report, say what was **not** searched, in `notes`. Read them:
what was said in a recording without a transcript is not searched, and backups and other systems
are not either. In a text, a name in another order, a number in words and a number of fewer than
eight digits can be missed. `complete` is `true` only if the run came to its end and every version
could be read. If not, the exit code is not 0. An encrypted vCon, for example, has a line
`not-looked-into`.

If a run ends before its end, its last line has `next`. Give that with `--after` to another run,
which lists the rest. A list without a last line comes from a run that was stopped: run it again
from the start. Two tenants can search at once, one run each, and a run keeps its turn to its end.
Another one waits for a minute, or as long as `--retry-for` says.

The list names vCons of a person, so it is personal data. With `--out` the file is for you only;
with `>` the shell decides who can read it. Delete it and `person.json` when you have answered the
person. The server's audit log [keeps something too](@/docs/audit-log-records.md#what-a-search-for-a-person-leaves).

## Settings

Each setting is a line of the client file or an option, and the option wins:

| Client file | Option | Meaning |
|---|---|---|
| `url` | `--url` | The address, with `https://` |
| `key_file` | `--key-file`, or `--key-fd 3` to read the key from an open file descriptor | The file with the key. A file that other users can read is refused |
| `ca` | `--ca` | The certificate authority to trust, in place of those of the system |
| `tls_profile` | `--tls-profile` | `approved` leaves out two algorithms that [no NIST standard approves](@/docs/post-quantum-tls.md#the-coming-default). `cnsa2` is for a server with the [CNSA 2.0 profile](@/docs/cnsa2-tls.md) |
| `allow_classical_tls` | `--no-classical-tls`, `--allow-classical-tls` | `false` refuses a server [without a post-quantum key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange) (since 0.7.1) |

No option takes the key itself, because other users can see the command line.

## Exit codes

| Code | Means |
|---|---|
| 0 | Everything was done, and everything compared is the same. |
| 1 | A file could not be read or written. |
| 2 | The command line, the client file, the key, the journal or the certificate authorities are wrong. |
| 3 | At least one vCon is refused, by `check` or by the server. |
| 4 | `verify`: at least one vCon differs, or is not proven to be the same. |
| 5 | The server refuses the request: the key, its scopes, consent or a quota. |
| 6 | The server has no such vCon, or it was deleted. |
| 7 | No answer in time, or a server that is too busy or failed. Run the command again. |
| 8 | The answer is not one of a vcon-server. |
| 9 | Something is to be repaired first: the certificate is not trusted, or a vCon is damaged on the server. |
| 10 | `person find`: the list is there, but not everything could be looked into. |

## When a step fails

The report's `message` says what went wrong, and `problem` holds the server's
own [refusal](@/problems/_index.md).

| Message | Do |
|---|---|
| `other users may read or change the file` | Run the `chmod` that the message names, and think about who may have read the key. |
| `is plain HTTP, which is refused on this machine too` | Give the `https://` address that the message names. |
| `TLS: invalid peer certificate: UnknownIssuer`, or `BadSignature` | Give the server's certificate authority of now with `--ca`, or as `ca` in the client file. |
| `TLS: invalid peer certificate: certificate not valid for name` | Use the name in the certificate as the `url`. |
| `TLS: invalid peer certificate: certificate expired` | Renew the server's certificate, or correct the clock of this machine. |
| `failed to lookup address information` | Correct the name in `url`. |
| `Connection refused` | Correct the port in `url`, or start the server. |
| `this is not the answer of a vcon-server` | Check the address. A proxy answered, or it is another server, such as the Conserver. |
| `it is of another server or tenant` | Give each server and each tenant a journal of its own. |

## Limits

- One vCon at a time, in one connection. A folder of any size takes the memory
  of one vCon, and about 100 bytes for each line of the journal.
- A vCon of up to 64 MiB, and a gzipped one that inflates to up to 64 MiB;
  `--max-size` and `--max-inflated` set other limits.
- `person find`: two runs at once on a server, of two tenants. No setting
  changes that, and a run has no longest time: two tenants that search one
  time after the other can keep a third one waiting.
- It uses no proxy and follows no redirect.
- `Retry-After` is read as a number of seconds, not as a date.

## The library

The crate `vcon-client` does the same for a Rust program, and needs no async
runtime. Its README has an example, and `cargo doc -p vcon-client --open` shows
the rest. For other languages, start from the [client examples](@/docs/clients.md) or the
[OpenAPI description](@/docs/http-api.md#basics).

## Next

- [Send vCons from a program](@/docs/producers.md): the same with your own code.
- [Look through the vCons in a terminal](@/docs/tui.md), with the same client file.
