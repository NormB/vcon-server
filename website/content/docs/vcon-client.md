+++
title = "Use a server from another machine"
description = "Store, read, list, check and compare vCons on a vcon-server from another machine with the program vcon-client: its settings, each command, how a stopped run goes on, what verify proves, and the exit codes."
weight = 19

[extra]
group = "how-to"
recording_law = true
+++

`vcon-client` is one small program. It stores vCons on a running vcon-server,
reads them back, lists them, checks them before they are sent, and compares
your files with what the server holds. The machine it runs on needs no server,
no data directory and no locked memory. It is a [Rust library](#the-library)
too.

It is for this vcon-server, `github.com/NormB/vcon-server`. It does not work
with the Conserver, the vcon-server of
[vcon-dev](https://github.com/vcon-dev/vcon-server), whose API differs. It has
no command that administers a server, replaces a vCon or deletes one.

The program is new in release 0.6.6. A test runs the commands of this page,
from top to bottom, against a server.

## Before you start

- A running server that this machine reaches by the name in its certificate.
  [Getting started](@/docs/getting-started.md) sets one up.
- Linux or another Unix, and the program. From 0.7.2 each release has it for
  Linux on x86_64 and aarch64, as a Debian package and as an archive:
  [install the client](@/docs/install.md#install-the-client). Or build it with
  Rust 1.99 or later from a checkout of the tag `v0.6.6` or later of
  [the repository](https://github.com/NormB/vcon-server), and put
  `target/release/vcon-client` on your `PATH`:

  <!-- page-test: skip the test has the program already -->
  ```sh
  cargo build --release --locked -p vcon-client
  ```

- A tenant key with the `write` scope to store, and with `read` to read, list
  and compare. On the server's host, with the tenant's id in `$TENANT`:

  <!-- page-test: skip runs on the server's host -->
  ```sh
  sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read \
    --label client-1 --config /etc/vcon-server/vcon-server.toml | jq -r .token
  ```

- The file of the certificate authority, when this machine does not trust it
  already: for the certificate of getting started,
  `/usr/local/share/vcon-server/ca.pem`, copied from the server.
- `jq`, for the examples below.

## Say where the server is

Put the token in a file that only you can read. Make the file first, then
paste the token into it with an editor:

```sh
install -d -m 0700 ~/.config/vcon-client
touch ~/.config/vcon-client/client.token
chmod 600 ~/.config/vcon-client/client.token
```

Then write the client file. It is the file that
[`vcon-server tui`](@/docs/tui.md) and
[`vcon-server mcp`](@/docs/command-line.md#mcp-for-an-ai-agent) read, so one file
serves all three:

```sh
cat > ~/.config/vcon-client/client.toml <<EOF
url = "https://vcon.example.com:8443"
key_file = "$HOME/.config/vcon-client/client.token"
ca = "/usr/local/share/vcon-server/ca.pem"
EOF
```

The address is `https`, also for a server on this machine: `http://` is always
refused, before the key is read. Any local program can take the port while the
server is down, and a container or an SSH tunnel makes "the same machine"
uncertain.

Leave `ca` out to trust the authorities of the system. For a server
whose certificate the system does not trust, `ca` names the file of its
certificate authority, such as the `ca.pem` of getting started.
`tls_profile = "approved"` leaves out the two algorithms no NIST standard
approves ([the coming default](@/docs/post-quantum-tls.md#the-coming-default)),
and `tls_profile = "cnsa2"` connects to a server with the
[CNSA 2.0 profile](@/docs/cnsa2-tls.md). Since release 0.7.1,
`allow_classical_tls = false` refuses a server without a post-quantum key
exchange
([refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange)).

Each setting is an option too, which wins over the file: `--url`,
`--key-file`, `--ca`, `--tls-profile`, and `--no-classical-tls` or
`--allow-classical-tls`. `--key-fd 3` reads the key from an
open file descriptor, for a key in a secret store. No option takes the key
itself: other users could see it in the list of processes. A key file that
other users can read is refused, as the server refuses its own.

## Check a vCon before you send it

`check` needs no network and no key. It holds each file to
[the rules of the server](@/docs/storing-vcons.md#what-is-checked), and refuses
in the server's words:

```sh
mkdir calls
cat > calls/one.vcon <<'EOF'
{"vcon": "0.5.0", "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
 "created_at": "2026-10-23T00:00:00Z", "parties": [{"tel": "tel:+12025550142"}]}
EOF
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

## Store a folder

```sh
sed 's/bc46/bc47/' calls/one.vcon > calls/two.vcon
vcon-client --client ~/.config/vcon-client/client.toml \
  store calls --journal calls.journal 2> report.json | jq -r .result
jq -c '{result, stored, refused}' report.json
```

```text
stored
stored
{"result":"ok","stored":2,"refused":0}
```

`store` takes files, folders, and `-` for standard input. Of a folder it takes
the files that end in `.vcon`, `.json`, `.vcon.gz` or `.json.gz` and do not
start with a dot. It does not enter subfolders, and counts the other entries
as `ignored`. A vCon that the server refuses, or that is `damaged` on the
server's disk, does not stop the others.

**Output.** Results go to standard output, one JSON object a line. The last
line of standard error is the report, one JSON object. So it is for every
command, but `get`, whose standard output is the vCon itself.

## Go on after an error

Run the same command again. The report of a `store` that did not do everything
holds it, with its options, as `run_again`. Nothing is stored twice: the server
answers the same bytes with the version it has, also when the first answer was
lost on the way.

```sh
vcon-client --client ~/.config/vcon-client/client.toml \
  store calls --journal calls.journal | jq -r .result
```

```text
in-journal
in-journal
```

The journal saves the second sending. It is a text file with a line for each
vCon the server has confirmed: the SHA-256 of its bytes, its uuid, its
version and the name of its file. Like the file of the key, it must be closed
to other users. A file whose bytes are there is skipped, whatever its name; a
changed file is sent. Without `--journal`, a second run sends every file again, and is
just as right. A journal belongs to one server and one tenant, and one run at
a time can use it.

While the server is busy or does not answer, each request is repeated for up
to 60 seconds after its first failure (`--retry-for`), and `Retry-After` is
kept to. If the server asks to wait past that bound, the run ends at once and
says for how long. One try takes up to 60 seconds itself (`--timeout`). When it
begins to repeat, the client says so in one line on standard error, with the
reason. If the address is wrong, stop it with Ctrl-C.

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

`list` goes through every page, newest first. `--since` and `--until` bound
the time a vCon was first stored; `--max` stops early, and `--cursor` goes on
with the `next` of that run's report. `get` never writes over a file, and
makes one that only you can read. Without `--out`, a terminal is sent only
plain text: a gzipped vCon needs `--out` or a program that reads it.
`get --masked` reads the [masked view](@/docs/http-api.md#masked-view). For a tenant that requires
[consent](@/docs/http-api.md#reading-under-consent), give `--purpose` with `get`
and, since 0.7.3, with `list`, which then names only the vCons whose consent
record lists that purpose.

## Compare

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
encrypted vCon, `not_checked` in the line says so: equal bytes hold the same
signature, whoever made it. So the client does not look at a `crit` parameter
either; the server does, where it checks signatures or has the tenant's key.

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
- It uses no proxy and follows no redirect.
- `Retry-After` is read as a number of seconds, not as a date.

## The library

The crate `vcon-client` does the same for a Rust program, and needs no async
runtime. Its README has an example, and `cargo doc -p vcon-client --open` shows
the rest. For other languages, start from the [client examples](@/docs/clients.md) or the
[OpenAPI description](@/docs/http-api.md#basics).
