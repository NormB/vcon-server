# Changelog

All notable changes to this project are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

> **Install the [latest
> release](https://github.com/NormB/vcon-server/releases/latest). It contains
> the current security fixes.**

## [Unreleased]

### Added

- **Each release has a container image, `ghcr.io/normb/vcon-server`, for amd64
  and arm64.**
  - Was: You built the image yourself.
  - Effect: The server runs as not root, and the image has a health check. An
    attestation says which workflow made it.
  - Do: Nothing. The volumes of an image you built fit this one.
  - Docs: [Run it in a
    container](https://vcon-server.com/docs/container/#take-the-published-image)

- **Find the vCons of a person.**
  - Effect: `vcon-client person find` lists the live, replaced and deleted vCons
    of a person, says which are only possible, and names what it could not read.
  - Do: Give it a key with the scope `legal`. Programs can use the new route
    `POST /legal/person-find`.
  - Docs: <https://vcon-server.com/docs/vcon-client/#find-a-person>

### Changed

- **A start that cannot use its TLS certificate or key names the file.**
  - Effect: The message has the setting, the path and the kind of fault, such as
    `not PEM that can be read`, for both listeners.

## [0.7.7] - 2026-12-30

### Changed

- **A vCon with a recording is checked and shown several times faster.**
  - Effect: With 3 MiB of audio, the check of a vCon took 1.8 ms instead of
    10.8, and its masked view 2.8 ms instead of 12.4.
- **Audit log downloads and the expiry of many vCons take less time.**
  - Effect: A page of 10,000 records is made in about half the time, and a sweep
    lists 100,000 expired vCons in a fifth.
- **`libvcon` is version 0.1.4.**
  - Effect: It checks a vCon with a recording faster, and does what 0.1.3 does.
    The soname stays `libvcon.so.0.1`.
  - Do: Nothing. A program that uses it need not be compiled again.
  - Docs: [libvcon for C](https://vcon-server.com/docs/libvcon/)

### Fixed

- **A read that is sent a large body it does not need is answered.**
  - Was: The answer could be 503 `unavailable` with `Retry-After`, and sending
    it again never helped.
  - Docs: [The bodies held at
    once](https://vcon-server.com/docs/configuration/#the-bodies-held-at-once)

## [0.7.6] - 2026-12-28

### Added

- **`systemctl start` says when the server does not start.**
  - Was: With the port in use, for example, the start looked successful, and
    only the journal had the reason.
  - Do: Add `Type=notify` and `TimeoutStartSec=infinity` to your unit. Take both
    out again before a downgrade.
  - Effect: The message for a port in use names the port, the setting, and the
    command that finds the other program.
  - Docs: [Start it with
    systemd](https://vcon-server.com/docs/getting-started/#start-it-with-systemd)

### Changed

- **The glossary explains each term once, and pages link to it.**
  - Effect: Where a page first uses a term such as tenant, scope or legal hold,
    a link leads to its explanation in plain words.
  - Docs: [Glossary](https://vcon-server.com/docs/glossary/)
- **The first pages say what a vCon is, and lead to a stored one faster.**
  - Effect: Install, setup and the first vCon begin with the usual way. New are
    one vCon explained, and a script that sends a folder.
  - Docs: [What a vCon is](https://vcon-server.com/docs/what-a-vcon-is/)
- **The pages say which block to type and which one is the answer.**
  - Effect: The labels are "Run" and "Output". Only a command has a Copy button,
    and it no longer lies over the text on a phone.
- **The guides for daily use begin with the task and its answer.**
  - Effect: 15 pages on keys, tenants, search, audit logs, erasure, MCP and the
    console are rewritten. The guides are listed by what you want to do.
  - Docs: [How-to guides](https://vcon-server.com/docs/how-to/)
- **The guides for running a server say what to look at once a week.**
  - Effect: 10 pages on backups, keys, containers, retention, limits and logs
    are rewritten. New is a nightly backup job that tests each copy.
  - Docs: [Operations](https://vcon-server.com/docs/operations/)
- **The guides for storage and connections say first who needs them.**
  - Effect: 12 pages are rewritten. What no request uses yet has a group of its
    own, Preview. Tables stay readable on a phone.
- **A server with PostgreSQL takes its lock on the database again by itself.**
  - Effect: While a command that runs alone has the database, requests get 503
    and nothing is written.
  - Do: Watch `vcon_catalog_lock_losses_total`, new in `GET /metrics`.
  - Docs: [Catalogs in
    PostgreSQL](https://vcon-server.com/docs/postgres-catalog/)
- **Removing a busy tenant takes at most 30 seconds with PostgreSQL.**
  - Effect: Keys and other tenants can be changed meanwhile. After that the
    answer is 503 with `Retry-After`.
  - Docs: [Catalogs in
    PostgreSQL](https://vcon-server.com/docs/postgres-catalog/)
- **`rekey tenant` also finishes a rotation that 0.7.3 began.**
  - Effect: When it cannot, it stops, keeps the old key, and logs why.
  - Docs: [Revoke and rotate keys](https://vcon-server.com/docs/rotate-keys/)
- **A refused masked view has its status in the audit log.**
  - Effect: A view that is refused after the read has a second record.
  - Docs: [Audit log records](https://vcon-server.com/docs/audit-log-records/)
- **`libvcon` is version 0.1.3.**
  - Effect: It does what 0.1.2 does. The soname stays `libvcon.so.0.1`.
  - Do: Nothing. A program that uses it need not be compiled again.
  - Docs: [libvcon for C](https://vcon-server.com/docs/libvcon/)

### Fixed

- **An MCP message and a file that never have room together get 413, not 503.**
  - Was: With `url_fetch` on, the answer was `unavailable` with `Retry-After`,
    and sending it again never helped.
  - Do: Send such a vCon to `POST /vcons`.
  - Docs: [too-large](https://vcon-server.com/problems/too-large/)
- **An MCP client can read a vCon that is larger than its tenant's part.**
  - Was: One stored under a larger `limits.body` always got 503, since the
    message that asked for it counted as another request.

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

## [0.7.5] - 2026-12-28

### Changed

- **A release's archives are built when its commit lands, not at its tag.**
  - Was: The tag's run built everything, and published the crates after the
    GitHub release.
  - Effect: The run that builds attests. The tag's run verifies each file's
    attestation, signs the checksums, and publishes files and crates together.
  - Limit: A patch release no longer waits for the fuzz targets' planted panics
    and six install and Let's Encrypt guides. They run every night.
  - Do: Nothing; the commands to verify a release stay the same. Only a check
    of the provenance's source branch must ask for `main`, not the tag.
  - Docs: [Verifying a
    release](https://github.com/NormB/vcon-server/blob/main/SECURITY.md)
- **A tenant has at most 16 erasures of a party running at once.**
  - Effect: One more gets 503 `unavailable` with `Retry-After`, and is recorded.
    On a server with more than 16 CPUs the limit is one for each.
  - Do: If you send more at a time, send the refused ones again later.
  - Docs: [Fixed limits](https://vcon-server.com/docs/configuration/)
- **The tenants' requests take turns when vCons are read.**
  - Effect: Each tenant has a line of its own, and the lines take turns. A
    tenant alone still uses every CPU.
  - Do: Nothing.
  - Docs: [Configuration](https://vcon-server.com/docs/configuration/)
- **An erasure of a party that fails is in the audit log.**
  - Effect: It has an `erase_party` record with the status of its answer.
  - Docs: [Audit log records](https://vcon-server.com/docs/audit-log-records/)
- **An erasure whose cleaning fails is answered 200.**
  - Was: The answer was 500, though the party was erased and the record said so.
  - Effect: The server logs a warning. The next purge or start removes the old
    files, which no key opens.
- **A client that does not reach the server says why, and what to do.**
  - Was: `vcon-server mcp` printed `error sending request for url`, whatever was
    wrong. `vcon-client` was silent for 60 seconds.
  - Effect: Both name the certificate, the name or the port that is wrong.
    `vcon-client` says when it begins to repeat a request.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/)
- **One client file serves `vcon-server mcp`, `vcon-server tui` and
  `vcon-client`.**
  - Was: The `url` for `mcp` had to end in `/mcp`, and the others refuse that.
  - Effect: `mcp` adds `/mcp` to an address without a path.
  - Do: Nothing. An address that ends in `/mcp` works as before.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/)
- **A `forbidden` refusal says which scope the request needs.**
  - Effect: Its new member `detail` names the scope, and whether a tenant's or
    an operator's key can hold it. HTTP, MCP and `vcon-client` have it.
  - Do: Nothing. The other members stay as they are.
  - Docs: [forbidden](https://vcon-server.com/problems/forbidden/)
- **An MCP tool says which argument is wrong.**
  - Was: `invalid-arguments` said only that the arguments do not fit the tool.
  - Effect: Its new member `detail` names the argument that is missing or
    malformed, and those the tool takes. It repeats nothing that was sent.
  - Docs: [MCP](https://vcon-server.com/docs/mcp/)
- **An MCP client is told which tools that write it can call.**
  - Effect: The server's `instructions` name them, and say that the operator
    can name others in `mcp.write_tools`.
  - Docs: [MCP](https://vcon-server.com/docs/mcp/)
- **`libvcon` is version 0.1.2.**
  - Effect: Checking a small vCon takes less work. What is taken and what is
    refused stays the same, and so does the soname `libvcon.so.0.1`.
  - Do: Nothing. A program that uses it need not be compiled again.
  - Docs: [libvcon for C](https://vcon-server.com/docs/libvcon/)
- **The help pages of all 101 errors say what to check first, with commands.**
  - Effect: Each shows the error, its causes in order, the repair, and whether
    to send again. The list finds errors by status, text or task.
  - Docs: [Problem types](https://vcon-server.com/problems/)

## [0.7.4] - 2026-12-27

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Changed

- **`limits.body_memory` sets the memory for request bodies.**
  - Effect: By default 256 MiB, or four of the largest requests. Past it: 503
    `unavailable`. One tenant has half of it at most.
  - Do: If `LimitMEMLOCK` is a number, work it out again. A client that gets
    this 503 waits for `Retry-After` and sends again.
  - Docs: [Limits](https://vcon-server.com/docs/configuration/)
- **The JSON of one vCon may take 64 MiB once it is parsed.**
  - Effect: Past that the answer is 413 `too-large`. MCP messages are held to it
    too.
  - Limit: A stored vCon past it stays. It is not searched, not shown masked,
    and no party can be erased from it.
  - Docs: [Fixed limits](https://vcon-server.com/docs/configuration/)
- **A list under consent can end a page early.**
  - Effect: Such a page has a `next` to go on with, also when it is empty.
  - Do: Follow `next` until there is none. A cursor is good until the tenant's
    key is rotated.
- **An HTTP/2 connection carries at most 100 requests at a time, not 200.**
  - Effect: `limits.timeouts.idle` also counts while an answer waits for the
    client.
  - Docs: [Connection limits](https://vcon-server.com/docs/configuration/)
- **PostgreSQL: a server answers 500 after a key rotation until it is started
  again.**
  - Effect: `rekey tenant` keeps the old key while a vCon needs it. Removing a
    tenant that has a vCon or a legal hold answers 409.
  - Do: Upgrade every server of the database. Stop them all before a rotation.
  - Docs: [Catalogs in
    PostgreSQL](https://vcon-server.com/docs/postgres-catalog/)
- **A tenant without its `catalog.sqlite` stops the start.**
  - Effect: The message names both ways on. A start without `audit.anchor.file`
    logs a warning.
  - Do: To go back to an older copy, restore the whole data directory. Set
    `audit.anchor.file` to a file on another disk.
  - Docs: [Operations](https://vcon-server.com/docs/operations/)
- **At most 64 trusted keys are tried for one vCon.**
  - Effect: A signature that would need more is refused as `bad-signature`.
  - Do: If you trust more than 64 keys, let the signers name theirs in `kid`.
- **An export to Parquet writes NULL for a date its column cannot hold.**
  - Effect: The column holds the years 1677 to 2262.
  - Docs: [Export to Parquet](https://vcon-server.com/docs/export-parquet/)
- **`libvcon` is version 0.1.1.**
  - Effect: The version now rises in each release that changes the library's
    code. The soname stays `libvcon.so.0.1`.
  - Do: If you have 0.1.0, install 0.1.1 and restart the programs that use it.
  - Docs: [libvcon for C](https://vcon-server.com/docs/libvcon/)
- **A refusal for too many signatures, recipients or `crit` names says the
  numbers.**
  - Was: It named the rule and left the reader to count.
  - Effect: `detail` gives how many there are and how many are taken. The errors
    of `vcon` and `libvcon` carry the number too.
- **A tenant whose `catalog.sqlite` is lost can still be removed.**
  - Effect: `tenant remove --force --override-holds` takes it. Any other removal
    is refused, since nobody can say what the tenant kept.
- **`audit erasures-missing` reads the exported log once.**
  - Was: It read the log again for each erasure in it.
  - Effect: The time grows with the log, and no longer with the log times its
    erasures.

### Fixed

- **`audit erasures-missing --since --apply` keeps a newer subject.**
  - Effect: A subject or times set after the erasure stay. When a client wrote
    the vCon after the restore, they are taken only with `--trust-index`.
- **`vcon` signs and encrypts nothing that its own reader refuses.**
  - Effect: More than 16 signers or 64 recipients are an error before any key
    is used: `TooManySigners` or `TooManyRecipients`.
- **`vcon-client verify` compares a vCon that is past the limits of 0.7.3.**
  - Was: It answered `not-a-vcon` for more than 16 signatures or 64
    recipients, though the server holds the vCon.
- **PostgreSQL: a page that ended at the uuid of zeros left vCons out.**
  - Was: The next page went on after every vCon of that moment.
  - Effect: It goes on within that moment.
- **`restore --salvage` failed on a backup that holds a `SALVAGED.json`.**
  - Was: The files were recovered, and then removed when the report could not be
    written.
  - Effect: The report takes the next free name, which the output gives as
    `mark`.
- **`rekey master` makes the new root key's file durable before it is needed.**
  - Effect: The file and its name in the directory are both on disk first.

## [0.7.3] - 2026-12-26

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release. Programs that read vCons with `vcon`,
    `libvcon` or `vcon-client` need the update too.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Changed

- **A vCon has at most 16 signatures in one layer, and 64 recipients.**
  - Effect: More signatures are refused as `bad-jws`, more recipients as
    `bad-jwe`.
  - Limit: A stored vCon past these numbers stays and is read as before.
  - Docs: [Fixed limits](https://vcon-server.com/docs/configuration/)
- **Breaking: with `consent_required` on, a list and a search need a purpose.**
  - Effect: Without one they answer 400 `purpose-required`; with one they show
    only vCons whose consent record allows it. So do the MCP tools.
  - Limit: The setting is off by default, and then nothing changes. `purposes`
    in the 400 lists those that the tenant's records name.
  - Do: If a tenant has it on, send the header `Purpose` with `GET /vcons` and
    `POST /vcons/search`, and `purpose` with the MCP tools.
  - Docs: [Reading under consent](https://vcon-server.com/docs/http-api/)
- **The answer of `erase-party` has two more members.**
  - Effect: `erased.subject`, and `not_attributed.subject`, which is `true`
    while the vCon still has a subject.
  - Docs: [Erasing one party's
    data](https://vcon-server.com/docs/http-api/)

### Added

- **Erasing a party can erase the vCon's `subject` and its exact times.**
  - Effect: On request, `"subject": "erase"` removes the subject, and
    `"times": "coarse"` cuts each time to its day and rounds durations up to
    whole minutes.
  - Limit: The `uuid` stays, and one of version 7 or 8 holds a time.
  - Docs: [Erasing one party's
    data](https://vcon-server.com/docs/http-api/)
- **An export says which columns hold names and numbers, and can leave them
  out.**
  - Effect: The command and the manifest list them in `personal`.
    `export parquet --omit-names` writes neither `subject` nor `parties`.
  - Docs: [Export to Parquet](https://vcon-server.com/docs/export-parquet/)
- **The server warns at start when tenants have not set `live_retention`.**
  - Effect: One line with their number, and no name: their vCons are kept
    until somebody deletes them.
  - Do: Set a period, or `off` to say that this is meant.
  - Docs: [Expiry of live
    vCons](https://vcon-server.com/docs/retention-and-holds/)
- **`check` counts the vCons whose `uuid` holds a time.**
  - Effect: `uuids_with_time` on each tenant's line. The audit log keeps the
    `uuid` of an erased vCon.
  - Do: Where that matters, send vCons with a random `uuid`.
  - Docs: [A uuid can hold the time of a
    call](https://vcon-server.com/docs/audit-logs/)
- **`vcon-client list` takes `--purpose`.**
  - Effect: It lists the vCons of a tenant that requires consent, those that
    the purpose allows.
  - Docs: [The client](https://vcon-server.com/docs/vcon-client/)

## [0.7.2] - 2026-12-24

### Added

- **`signatures.refuse_unsigned` refuses a vCon with no signature.**
  - Effect: With both `true`, an unsigned vCon is refused with 422 `unsigned`,
    over HTTP and MCP. `signatures.require` means what it did.
  - Limit: An encrypted vCon that the server cannot open follows its tenant's
    `encrypted_vcons`, as before.
  - Docs: [Only signed
    vCons](https://vcon-server.com/docs/configuration/)
- **`vcon-server jwk` makes the file of `signatures.trusted_keys` from PEM.**
  - Effect: It prints a JWK Set with the `alg` and a `kid` for each public
    key, certificate or private key it is given, ML-DSA included.
  - Do: When a signer writes a `kid` of its own, give it with `--kid`.
  - Docs: [The key of a signer](https://vcon-server.com/docs/command-line/)
- **Each release has the client program, `vcon-client`, ready to run.**
  - Was: It was on crates.io alone, so it needed a Rust compiler.
  - Effect: An archive and a Debian package for x86_64 and aarch64, with
    checksums, attestations and an SBOM, as the server has.
  - Limit: They need glibc 2.34 or later.
  - Docs: [Install the client](https://vcon-server.com/docs/install/)

### Changed

- **A command line that does not parse is answered in one form.**
  - Effect: `vcon-server` and `vcon-client` name the option and the reason.
  - Do: Name the file of a key or a token. The key itself, or an argument with
    a line break, is not taken.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/)

### Security

- **The server and libvcon have 55 places of unsafe code; they had 92.**
  - Effect: Calls for files and their locks, limits, signals and the terminal
    go through the crate rustix, whose interface is safe. They do what they
    did.
  - Docs: [Unsafe code](https://vcon-server.com/docs/security/)

## [0.7.1] - 2026-12-24

### Changed

- **`cert create` makes two certificates in the same files.**
  - Was: One, with ECDSA P-256.
  - Effect: The classical one comes first; the second has ML-DSA-65, the
    post-quantum signature of FIPS 204. `ca.pem` holds both authorities.
  - Do: For one alone, give `--algorithm es256`, `ml-dsa-65` or `ml-dsa-87`;
    the last is for `tls.profile = "cnsa2"`.
  - Docs: [Certificates](https://vcon-server.com/docs/command-line/)
- **Two private keys in the file of `tls.key` are two certificates.**
  - Was: The first was used, and the second one not looked at.
  - Effect: One for ML-DSA and a classical one are both served; two of one
    kind stop the start.
  - Docs: [A post-quantum
    certificate](https://vcon-server.com/docs/post-quantum-tls/)
- **An error in a file names the line, the column, the key and the reason.**
  - Effect: One form for the configuration, a client file and a hosts file, and
    one text for every file that is not PEM.
  - Docs: [Configuration](https://vcon-server.com/docs/configuration/)

### Added

- **`tls.allow_classical_tls = false` refuses every TLS peer without a
  post-quantum key exchange.**
  - Effect: Listeners and the server's own connections take TLS 1.3 with
    X25519MLKEM768 or SecP256r1MLKEM768 only (ML-KEM, FIPS 203).
  - Do: For a client, set `allow_classical_tls` in its client file, or give
    `vcon-client` `--no-classical-tls`.
  - Limit: The default still lets classical peers in.
  - Docs: [Refuse a classical key
    exchange](https://vcon-server.com/docs/post-quantum-tls/)
- **A listener serves an ML-DSA certificate beside a classical one.**
  - Effect: With both pairs in the files of `tls.cert` and `tls.key`, each
    client gets the one it can check. `fleet inventory` warns of each.
  - Docs: [A post-quantum
    certificate](https://vcon-server.com/docs/post-quantum-tls/)

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Changed

- **A signature or an encrypted vCon with a `crit` parameter is refused.**
  - Effect: Such a signature does not verify, such an encrypted vCon does not
    open, and `detail` says why. A good signature beside it counts.
  - Limit: Where the server checks no signature and has no key, a vCon is
    stored as before.
  - Docs: [Signed vCons](https://vcon-server.com/docs/configuration/)

## [0.7.0] - 2026-12-24

### Changed

- **Breaking: `allow_http` reaches a service on this machine only.**
  - Was: `storage.s3` and `export.s3` took an `http://` endpoint on any host.
  - Effect: Only 127.0.0.0/8, `::1` and names that resolve to nothing else
    are accepted, through no proxy; the start stops at any other.
  - Do: Give a service on another machine a certificate, then set its
    `https://` address and `ca_file`.
  - Docs: [Plain HTTP](https://vcon-server.com/docs/configuration/)
- **Breaking: a server serves the MCP tools that write only when
  `mcp.write_tools` names them.**
  - Was: All 11 were served to every key whose scopes allow them.
  - Do: Name the tools your agents use, such as
    `write_tools = ["vcon_store"]`, in the `[mcp]` table.
  - Effect: Another one is not listed, and a call to it is answered
    `unknown-tool`.
  - Limit: The tools that read, and the HTTP API, do not change.
  - Docs: [Tools that write](https://vcon-server.com/docs/mcp/)
- **Breaking: the hints of five MCP tools say what the tools can do.**
  - Effect: `vcon_replace`, `legal_release` and `admin_tenant_retention` are
    destructive; `vcon_store` and `vcon_replace` may reach another service.
  - Limit: The scope each needs does not change.
  - Docs: [Tools](https://vcon-server.com/docs/mcp/)
- **Breaking: a new key's label is 1 to 128 characters.**
  - Effect: A longer one, an empty one, and one with a control character or a
    space at either end is refused with 422 `invalid-body`.
  - Limit: Keys that exist keep their labels.
  - Docs: [HTTP API](https://vcon-server.com/docs/http-api/)
- **The catalogs move to schema version 18, a PostgreSQL database to schema
  version 23.**
  - Effect: `vcon-server migrate`, or the first start, makes the tables of the
    audit checkpoints again with room for ML-DSA signatures. No checkpoint
    or key changes.
  - Do: Back up first, and on PostgreSQL run `vcon-server migrate`: release
    0.6.6 and earlier refuse the data afterwards.
  - Docs: [On-disk format](https://vcon-server.com/docs/on-disk-format/)
- **`backup` warns when it writes a plain copy.**
  - Effect: One line on standard error; the copy is as before. With
    `backup.require_sealed = true`, a plain one is refused.
  - Do: Seal the backup, or write `require_sealed = false`: from 1.0 on, a
    plain one is refused without it.
  - Docs: [Announced for 1.0](https://vcon-server.com/docs/stability/)
- **`rekey master` lists the sealed backups that need the old root key.**
  - Effect: It stops there, and changes nothing.
  - Do: Keep the old key until they are gone, or run it again with
    `--acknowledge-backups`.
  - Limit: Only backups in the journal beside `backup.signing_key`.
  - Docs: [Keys over
    time](https://vcon-server.com/docs/sealed-backups/)

### Added

- **`backup` can seal a backup to custodians, whose keys the server never
  has.**
  - Effect: Whoever has the backup and the master key, or the transit
    key's use, reads nothing. A changed or cut backup is found.
  - Do: Make a key pair for each custodian on another machine with `backup
    keygen`, set `[backup]`, and rehearse a restore before you rely on it.
  - Limit: With every private seal key lost, the backups are lost.
  - Docs: [Seal backups to a
    custodian](https://vcon-server.com/docs/sealed-backups/)
- **`backup verify` checks a sealed backup without a private key, and
  `restore` opens one.**
  - Effect: `restore` writes the directory only when every check passed, and
    says what was proven and what was not checked. `--rehearse` writes
    nothing.
  - Docs: [Sealed backups](https://vcon-server.com/docs/command-line/)
- **`check --restored <dir>` checks a restored data directory.**
  - Effect: Only the root key comes from the configuration, so a live bucket
    or database cannot stand in for the backup.
  - Docs: [Rehearse a
    restore](https://vcon-server.com/docs/sealed-backups/)
- **The format of a sealed backup is written down for other programs.**
  - Effect: On-disk format `sealed-backup`, version 1, with test vectors and
    a second reader in Python.
  - Docs: [The sealed backup
    format](https://vcon-server.com/docs/sealed-backup-format/)
- **Signed vCons may be signed with ML-DSA, the post-quantum signature of
  FIPS 204.**
  - Effect: `signatures.trusted_keys` takes `AKP` keys (RFC 9964) and a
    signature with `ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87` verifies with them.
  - Do: To accept nothing else, set `signatures.algorithms` and
    `signatures.require`.
  - Limit: The vCon draft recommends `RS256`, so such a vCon gets a warning.
    Encryption of vCons stays classical: JOSE has no standard for ML-KEM.
  - Docs: [Signed vCons](https://vcon-server.com/docs/configuration/)
- **`signatures.algorithms` names the signature algorithms that count.**
  - Effect: A signature by any other algorithm does not verify, and the
    refusal says that its algorithm is not allowed.
  - Docs: [Signed vCons](https://vcon-server.com/docs/configuration/)
- **The answer to a store of a signed vCon names the signature's algorithm.**
  - Effect: The header `Vcon-Signature`, the member `signature` of the MCP
    tools' results, and one line in the log.
  - Docs: [HTTP API](https://vcon-server.com/docs/http-api/)
- **`audit.signature_algorithm` signs the audit checkpoints with ML-DSA.**
  - Effect: Each log gets a new key with its next checkpoint; what the old
    key signed still verifies. The default stays `ed25519`.
  - Limit: A checkpoint signed with `ML-DSA-65` takes about 3 KB more.
  - Docs: [Audit logs](https://vcon-server.com/docs/audit-logs/)
- **`audit verify` says which key signed the last checkpoint.**
  - Effect: The member `signed_by` names its `key_id` and `alg`. A checkpoint
    by a key older than the one before it breaks the log.
  - Do: After a change to ML-DSA, compare it with a copy of the new key kept
    outside the server.
  - Docs: [Audit logs](https://vcon-server.com/docs/audit-logs/)
- **The `vcon` library signs with ML-DSA and verifies signed vCons.**
  - Effect: `vcon::write::MlDsa` and the module `vcon::verify`, with the
    feature `aws-lc` or `openssl`.
  - Docs: [Library](https://vcon-server.com/docs/library/)
- **`libvcon` checks and builds vCons from a C program.**
  - Effect: A C library for programs such as a SIP proxy. It refuses in the
    server's words, and a program that forks can use it.
  - Do: Build and install it as its page says.
  - Limit: Its own version is 0.1.0, and its interface may change. It sends
    nothing, verifies no signature and does not write the SIP `Call-ID`.
  - Docs: [libvcon for C](https://vcon-server.com/docs/libvcon/)

### Fixed

- **The MCP audit tools say when a page ends before the log does.**
  - Was: `truncated` was false when `limit` cut the page.
  - Effect: The answer also gives the `after` it was read from.
  - Docs: [Audit tool](https://vcon-server.com/docs/mcp/)
- **`vcon_list` says which bounds it applied, and when more vCons follow.**
  - Was: `truncated` was false when `limit` cut the page.
  - Effect: The member `looked` holds the limit, the cursor, `since` and
    `until`, so an empty answer is not read as "there are none".
  - Docs: [MCP](https://vcon-server.com/docs/mcp/)

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

## [0.6.6] - 2026-12-24

### Fixed

- **Two overlapping stores of the same bytes both succeed.**
  - Was: One of them was refused 409 `conflict`, though its vCon was stored.
  - Effect: It is answered 200 with the stored version, as when it comes
    second.
  - Docs: [Storing vCons](https://vcon-server.com/docs/storing-vcons/)
- **The OpenAPI description lists 429 for the four checkpoint reads.**
  - Was: They answered it past a request rate, and the description did not
    say so.
  - Docs: [HTTP API](https://vcon-server.com/docs/http-api/)

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release. If a start names a key of
    `signatures.trusted_keys`, replace that key.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Added

- **`tls.profile = "approved"` offers only TLS algorithms that a NIST
  standard approves.**
  - Effect: X25519MLKEM768, secp256r1 and secp384r1 with AES-GCM, in the
    server, the client file and `vcon-scale`.
  - Docs: [The coming default](https://vcon-server.com/docs/post-quantum-tls/)
- **The server can be built on the system's OpenSSL in place of AWS-LC.**
  - Effect: `--no-default-features --features openssl,s3,tui` uses OpenSSL 3.5
    or later for TLS, data at rest and the catalogs.
  - Limit: S3 request signatures and the PostgreSQL password login use other
    code. The release binaries stay on AWS-LC.
  - Docs: [Cryptography](https://vcon-server.com/docs/cryptography/)
- **`vcon-server --version` and `check` name the cryptographic library.**
  - Effect: `--version` prints a second line; `check`'s summary has a member
    `crypto`.
  - Do: In a script that reads the version, use `vcon-server -V`, which prints
    one line.
  - Docs: [Cryptography](https://vcon-server.com/docs/cryptography/)
- **`vcon-client` stores, reads, lists, checks and compares vCons from
  another machine.**
  - Effect: One program and a Rust library, with no server installed; a
    stopped folder goes on, and nothing is stored twice.
  - Do: Get it as its page says, and give it the client file that
    `vcon-server tui` reads.
  - Limit: It is for this vcon-server, not for the Conserver of vcon-dev, and
    has no command that administers, replaces or deletes.
  - Docs: [Use a server from another
    machine](https://vcon-server.com/docs/vcon-client/)
- **The `vcon` library names each refusal as the server does.**
  - Effect: `Rejection::slug` and `Rejection::title` give the problem type and
    the title that vcon-server answers with.
  - Docs: [The vcon library](https://vcon-server.com/docs/library/)
- **`cert create` makes a certificate for a first try or a private network.**
  - Effect: One command writes `cert.pem`, `key.pem` (0600) and `ca.pem` for
    the names given, says when they expire, and overwrites nothing.
  - Limit: No client trusts it by itself: give each a copy of `ca.pem`.
  - Docs: [Certificates](https://vcon-server.com/docs/command-line/#certificates)
- **Each start warns of every service the server reaches over plain HTTP.**
  - Effect: One line for each table with an `http://` address, and one when
    AWS role credentials may come over HTTP.
  - Do: Use `https://` addresses; set `storage.s3.access_key_id` to avoid the
    role.
  - Docs: [Logs](https://vcon-server.com/docs/operations/#logs)

### Changed

- **A build without the default features must name its cryptographic
  library.**
  - Do: Add `aws-lc` to the features, as in `--no-default-features --features
    aws-lc`.
  - Effect: Without it the build stops and says so. The release binaries and a
    plain `cargo install` are not affected.
  - Docs: [Cryptography](https://vcon-server.com/docs/cryptography/)
- **The S3 client keeps to `tls.profile`.**
  - Effect: The server sends the AWS SDK's requests with its own HTTPS client,
    on the same algorithms as every other connection.
  - Limit: A `storage.s3.prefix` with `.` or `..` between slashes is refused,
    since it cannot be sent as it is signed.
  - Docs: [Connections](https://vcon-server.com/docs/post-quantum-tls/)
- **The cryptographic library makes the nonce of every sealed value.**
  - Effect: Nothing to see. The format does not change, and each release
    reads what the other sealed.
  - Docs: [Security](https://vcon-server.com/docs/security/)
- **A start without a certificate says how to get one.**
  - Effect: The refusal names `tls.cert` and `tls.key`, and the `cert create`
    command to run. There is still no plain HTTP mode.
  - Docs: [On the wire](https://vcon-server.com/docs/security/#on-the-wire)
- **The example clients take only an address that begins with `https://`.**
  - Effect: Any other address is an error.
  - Docs: [Client examples](https://vcon-server.com/docs/clients/)
- **The website's footer has the same groups as sipnab.com and
  scitt-server.com.**
  - Effect: It shows the newest release, linked to its notes, and links the
    changelog, the AI policy, the license and three related projects.

### Deprecated

- **X25519 alone and ChaCha20-Poly1305 leave the default TLS profile in a
  later release.**
  - Effect: Nothing changes yet. The log names each peer that used one of
    the two, and `GET /metrics` says when one was last used.
  - Do: Try `tls.profile = "approved"`, which leaves both out, or set
    `"hybrid"` to keep them after the change.
  - Limit: Only a peer that has neither secp256r1, secp384r1 nor
    X25519MLKEM768, or that has no AES-GCM, loses its connection.
  - Docs: [The coming default](https://vcon-server.com/docs/post-quantum-tls/)

## [0.6.5] - 2026-12-23

### Fixed

- **`backup` copies `registry.key`, which a backup under OpenBao or Vault
  needs.**
  - Effect: A backup of this release has the file.
  - Do: Copy `registry.key` from the data directory into every backup 0.6.2
    to 0.6.4 made, before the next `rekey master`.
  - Limit: Only a root key in OpenBao or Vault; a master key file is not
    affected.
  - Docs: [Repair a backup](https://vcon-server.com/docs/openbao-transit/)
- **`backup` opens the copy before it reports success.**
  - Effect: A copy that does not open is removed, with exit 1. The output
    names the key the copy needs and any file not copied.
  - Docs: [Backup](https://vcon-server.com/docs/command-line/)
- **A missing `registry.key` is named as missing, with how to repair it.**
  - Was: `check` and the server said that the data was under the master key
    file, and to move it.
  - Docs: [When a step fails](https://vcon-server.com/docs/openbao-transit/)
- **A tenant that is full can erase a party.**
  - Was: An erasure of a vCon with one version was refused 507
    `quota-exceeded`.
  - Effect: No storage quota refuses an erasure.
  - Docs: [Erase one party's data](https://vcon-server.com/docs/erase-party/)
- **`key_wrap.idle_close_after` closes the tenants no request uses.**
  - Effect: Background jobs are no use, and leave closed tenants closed.
  - Limit: With PostgreSQL catalogs the checkpoint job still opens each
    tenant in turn.
  - Docs: [Open tenants](https://vcon-server.com/docs/bound-open-tenants/)
- **A refused MCP `legal_release` is recorded as `release`.**
  - Effect: The record names the action that was asked for.
  - Docs: [Audit records](https://vcon-server.com/docs/audit-log-records/)
- **`catalog move --to local` refuses a directory with a `registry.key`.**
  - Was: It copied everything, and then could not open the copy.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/)

### Security

- **A `registry.key` that other users may read or change is refused.**
  - Effect: The server and the commands hold it to the rule for the master
    key file, in the data directory and in a copy.
  - Do: If a start names the file, run `chmod 600` on it.
  - Docs: [registry.key](https://vcon-server.com/docs/security/)
- **The pages say who can open a backup under OpenBao or Vault.**
  - Effect: Whoever may decrypt with the service's key opens it, also after
    `rekey master`.
  - Do: Keep the backups and the right to decrypt with different people.
  - Docs: [Who may open a backup](https://vcon-server.com/docs/openbao-transit/)

### Added

- **`check` names the OpenSSL compiled into the server.**
  - Effect: The summary line has a member `openssl`, such as
    `OpenSSL 4.0.4 1 Dec 2026`.
  - Docs: [Checking](https://vcon-server.com/docs/command-line/#checking)

### Changed

- **New object files are spread over 256 directories.**
  - Effect: Each goes to `objects/ab/<version id>`, so one tenant can hold
    far more than one ext4 directory takes; a backup is laid out the same.
  - Limit: A downgrade reaches back to 0.6.3 and no further: 0.6.2 finds
    none of the new files.
  - Do: Nothing; files already stored stay where they are and are read there.
  - Docs: [Upgrade](https://vcon-server.com/docs/upgrading/)

## [0.6.4] - 2026-12-22

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Changed

- **The bundled OpenSSL moves from 3.6.3 to 4.0.4.**
  - Was: OpenSSL ended its support for 3.6 on 2026-11-01.
  - Effect: SQLCipher encrypts the catalogs with a supported OpenSSL; the
    file format does not change.
  - Docs: [Keys](https://vcon-server.com/docs/security/#keys)
- **The documented systemd unit keeps the server apart from the host.**
  - Effect: It has a `/tmp` of its own, cannot gain privileges, and sees
    `/usr`, `/boot` and `/etc` read-only.
  - Do: Add `PrivateTmp=yes`, `NoNewPrivileges=yes` and
    `ProtectSystem=full` to the unit you run, and restart it.
  - Docs: [Start it with systemd](https://vcon-server.com/docs/getting-started/)

## [0.6.3] - 2026-12-22

### Added

- **The server logs which job held a tenant's catalog for long.**
  - Effect: One `WARN` line for each hold of a second or longer; with
    `log.catalog_holds = true`, totals by job and class each minute.
  - Limit: Catalogs in the data directory only.
  - Docs: [Logs](https://vcon-server.com/docs/operations/#logs)
- **A directory that takes no more files is named as such.**
  - Effect: A write it refuses is answered 507 `directory-full`, not 500,
    logged with its reason, and leaves nothing.
  - Do: See the page for the ways out; ext4 without `large_dir` has the
    limit.
  - Docs: [Directory full](https://vcon-server.com/docs/troubleshooting/)
- **Object files are read below their first two digits too.**
  - Effect: A file at `objects/ab/<version id>` is read, checked, backed up
    and removed as one in `objects/`; new files still go there.
  - Docs: [Files](https://vcon-server.com/docs/operations/)

### Changed

- **A request waits at most 30 seconds for its tenant's catalog.**
  - Effect: Then it is answered 503 `unavailable` with `Retry-After: 10`,
    and nothing is stored.
  - Do: Have clients send such a request again after that many seconds.
  - Limit: Catalogs in the data directory only; a disk that does not answer
    still holds a write.
  - Docs: [unavailable](https://vcon-server.com/problems/unavailable/)

### Fixed

- **A purge sweep lets a large tenant's requests in between.**
  - Effect: Each sweep's recovery and purge, and the audit checkpoint,
    read the catalog 4,096 rows at a time and let requests in between.
  - Limit: Catalogs in the data directory only.
  - Docs: [Scale numbers](https://vcon-server.com/docs/scale/)

## [0.6.2] - 2026-12-22

### Added

- **`catalog move --to local` moves the catalogs back to a data directory.**
  - Effect: The same copy and comparison the other way; then the bucket's
    claim moves to the data directory.
  - Do: Empty the data directory of catalogs, run the move, remove
    `[catalog]`.
  - Docs: [Move them back](https://vcon-server.com/docs/postgres-catalog/)
- **`keys.expiry_warning_days` sets when a key's expiry is warned of.**
  - Effect: The daily warning and `vcon_keys_expiring_soon` count keys
    expiring within that many days, 1 to 365; start and `check` refuse
    others.
  - Docs: [Key expiry](https://vcon-server.com/docs/operations/#key-expiry)
- **`audit verify` checks an audit log and names its first broken record.**
  - Effect: A tenant's or the admin log, live or exported, against its
    leaves, signed checkpoints, kept copies and pinned keys.
  - Do: Keep copies of `GET /audit/checkpoints`; run it with `--witness`.
  - Docs: [Verify an audit log](https://vcon-server.com/docs/read-audit-logs/)
- **`GET /admin/inventory` reports a server to the operator of several.**
  - Effect: Release, catalogs, disk, expiring keys and certificates,
    purges, checkpoints, sweep and health, for an `inventory` key; off by
    default.
  - Do: Set `fleet.inventory = true`, then
    `key create --operator --scope inventory`.
  - Docs: [Read several servers as a fleet](https://vcon-server.com/docs/fleet/)
- **`vcon-server fleet inventory` reads every server of a hosts file.**
  - Effect: At most 64 at once; groups servers by archive, reports
    expiring keys and certificates, pending catalogs and split releases;
    exits 1 on any.
  - Docs: [Read several servers as a fleet](https://vcon-server.com/docs/fleet/)

### Changed

- **The server warns 31 days before a key expires, not 14.**
  - Effect: The daily warning and `vcon_keys_expiring_soon` start 17 days
    sooner by default.
  - Do: Set `keys.expiry_warning_days = 14` in `[keys]` to keep 0.6.1's
    period.
  - Docs: [Key expiry](https://vcon-server.com/docs/operations/#key-expiry)
- **The root key can live in OpenBao's or Vault's transit engine.**
  - Effect: The service wraps the root and each tenant's key; its key
    never leaves it. Catalogs in the data directory only.
  - Do: Add `[key_wrap.openbao-transit]`, run
    `rekey master --to-backend openbao-transit`, set `key_wrap.backend`.
  - Limit: `master_key` is required only with `key_wrap.backend = "file"`,
    and refused with a key backend.
  - Docs: [OpenBao or Vault](https://vcon-server.com/docs/openbao-transit/)

### Fixed

- **Removing a tenant works with the smallest PostgreSQL pool.**
  - Effect: With `catalog.postgres.pool = 2` a removal deleted the
    objects, then failed waiting for a connection it held itself.
  - Do: Repeat a removal that failed this way.

## [0.6.1] - 2026-12-18

### Added

- **`catalog move --to postgres` moves the catalogs into PostgreSQL.**
  - Effect: Registry, tenants, holds, erasures and audit trees are copied
    and compared before the bucket's claim moves; a stopped move changes
    nothing.
  - Do: Stop the servers, migrate an empty database, run the move.
  - Docs: [Move them](https://vcon-server.com/docs/postgres-catalog/)
- **`vcon-server stop --config <file>` stops one server and no other.**
  - Effect: It signals the server holding that data directory, waits
    until it exits, and leaves other servers and containers alone.
  - Do: Use it in place of `kill "$(pidof vcon-server)"` or `pkill`.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/#serving)
- **The server warns 14 days before a key expires.**
  - Effect: Once a day it logs a warning naming each such key, its tenant
    and `expires_at`; `GET /metrics` adds `vcon_keys_expiring_soon`.
  - Do: Alert on the gauge, and replace each key before it expires.
  - Docs: [Key expiry](https://vcon-server.com/docs/operations/#key-expiry)
- **A glossary and a troubleshooting page.**
  - Effect: The glossary tells the two meanings of "tenant key" apart;
    troubleshooting links every page's "when a step fails".
  - Docs: [Troubleshooting](https://vcon-server.com/docs/troubleshooting/)
- **Scale numbers for release 0.6.0: 100,000 vCons.**
  - Effect: CI's run on the release's commit is published; the two
    10,000-vCon pilots are marked as builds before 0.4.12 and 0.4.13.
  - Docs: [Scale numbers](https://vcon-server.com/docs/scale/#results)
- **The home page and README list the known limitations of 0.6.**
  - Effect: The PostgreSQL preview, no KMS or HSM, no sign-in, one node,
    and the published scale, each with its page.
  - Docs: [vcon-server.com](https://vcon-server.com/)

### Changed

- **PostgreSQL 18 is the one release supported for the catalogs.**
  - Effect: On PostgreSQL 17 or earlier the server warns `PostgreSQL 16
    is not supported; 18 is`, and `check` reports it in `catalog_problem`.
  - Do: Move the catalog database to PostgreSQL 18; grant `MAINTAIN` as
    the page says if schema version 7 ran on PostgreSQL 16.
  - Limit: CI tests PostgreSQL 18 only; the PostgreSQL 16 jobs are gone.
  - Docs: [PostgreSQL catalogs](https://vcon-server.com/docs/postgres-catalog/)
- **The OpenAPI description types the warnings body of a store and a
  replace.**
  - Effect: The `200` and `201` of `POST /vcons`, and `PUT`'s `200`,
    give the `Warnings` schema; no warnings is still no body.
  - Do: Generate clients again to read the warnings.
  - Docs: [Producers](https://vcon-server.com/docs/producers/#read-the-warnings)
- **The client examples and the how-tos write draft -05 vCons with
  version 8 uuids.**
  - Effect: Each client prints the warnings of every store and replace;
    the how-tos store `"vcon":"0.5.0"`, with sessions where they hold
    dialogs.
  - Do: Make version 8 uuids in producers, as each client does.
  - Docs: [Producers](https://vcon-server.com/docs/producers/#make-a-version-8-uuid)
- **The erasure's docs, OpenAPI text and messages name the -05 members
  first.**
  - Effect: `redacted_from` and `amended_from` lead, with `redacted` and
    `amended` for 0.4.0; the design page's example is a 0.5.0 vCon.
  - Docs: [Per-party
    erasure](https://vcon-server.com/docs/per-party-erasure/#a-vcon-that-stays-a-vcon)
- **The scale harness and the console tests send draft -05 vCons.**
  - Effect: `vcon-scale` stores `"vcon":"0.5.0"` with a session and a
    version 8 uuid, so it draws no warning; earlier runs sent 0.4.0.
  - Docs: [Scale numbers](https://vcon-server.com/docs/scale/)
- **The page on rotating the master key checks each step.**
  - Effect: The destroy step refuses unless the
    new key is configured, `check` passed and the vCon read back.
  - Do: Run the steps one at a time, as the page now shows them.
  - Docs: [Rotate
    keys](https://vcon-server.com/docs/rotate-keys/#rotate-the-tenant-key-and-the-master-key)
- **Getting started makes a key for health checks alone.**
  - Effect: `monitor` is an operator key with only `metrics`; `/health`
    answers any valid key.
  - Do: Give existing monitors such a key and revoke their `read` key.
  - Docs: [Health
    checks](https://vcon-server.com/docs/operations/#health-checks)
- **The home page's first look works as written, and code survives
  pages fetched without JavaScript.**
  - Effect: It uses port 8443, the CA file, a read key and shows real
    answers; emails in code are no longer obfuscated.
  - Docs: [vcon-server.com](https://vcon-server.com/#first-look)
- **Every example URL names the port or `$URL`.**
  - Effect: The API reference, producers, retention and client pages no
    longer send to port 443 by accident.
  - Docs: [HTTP API](https://vcon-server.com/docs/http-api/#basics)
- **Getting started shows each key's expiry, and producers every
  answer.**
  - Effect: Producers adds `401 key-expired`, `429` with `Retry-After`,
    `507` and `503`, and says a replace needs `read` too.
  - Do: Back off on `429` for `Retry-After`; replace keys before expiry.
  - Docs: [Producers](https://vcon-server.com/docs/producers/#what-each-answer-means)
- **Security's theft table covers every secret the server holds.**
  - Effect: Rows for the TLS key, decryption keys, PostgreSQL
    credentials, anchor file and S3 secret.
  - Docs: [What each theft
    gives](https://vcon-server.com/docs/security/#what-each-theft-gives)
- **The three sign-in preview how-tos are listed apart.**
  - Effect: They sit under "Preview: features no request uses yet".
  - Docs: [How-to guides](https://vcon-server.com/docs/how-to/)
- **The pages say which classical TLS group the server prefers.**
  - Effect: secp384r1, then the client's first of X25519 and
    secp256r1; an X25519-only key share costs one round trip.
  - Docs: [Post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/)
- **The website is easier to start with, in sipnab.com's look.**
  - Effect: The home page shows an install command, three steps to a
    first vCon and an encryption section; code blocks have Copy buttons.
  - Do: Nothing; every address stays the same.
  - Docs: [vcon-server.com](https://vcon-server.com/)
- **The site and READMEs no longer call the release "not yet for
  production".**
  - Effect: The status line reads "0.6.0 released"; the 1.0 checklist is
    the work planned before 1.0, the first stable release.
  - Docs: [The 1.0
    checklist](https://vcon-server.com/docs/production-checklist/)

### Fixed

- **The home, start, operations and security pages say only what the
  code does.**
  - Effect: Each claim matches the code; a feature newer than the pinned
    release says "from 0.6.1", which a test holds.
  - Do: On 0.6.0, stop a server with `pkill -TERM -u vcon -x vcon-server`.
  - Docs: [Getting
    started](https://vcon-server.com/docs/getting-started/#stop-it-and-start-it-again)
- **Every refusal of the HTTP API is now a problem document.**
  - Was: An unknown path or method, and search while off, answered 404 or
    405 with no body; a non-UTF-8 path parameter, a plain-text 400.
  - Effect: They answer `no-route` (404) or `method-not-allowed` (405,
    with `Allow`) as `application/problem+json`; MCP is unchanged.
  - Do: Nothing; a client reading the status alone works as before.
  - Docs: [Problem types](https://vcon-server.com/problems/)
- **A failed `backup` leaves no half-written directory.**
  - Was: A backup that failed after it began left its directory, so the
    next `backup` to that path was refused as already there.
  - Effect: A failed backup removes what it wrote; the path is free again.
  - Do: Nothing.
  - Docs: [Back up and
    restore](https://vcon-server.com/docs/backup-and-restore/)
- **The problem pages and the development pages say what the code does.**
  - Effect: Each problem page names every case that answers it; the CI,
    perf gate, mutation and conformance counts are current or dated.
  - Docs: [Problem types](https://vcon-server.com/problems/)
- **`check` writes nothing in the data directory again.**
  - Was: `check` and the other commands that run alone emptied `lock`,
    where a server leaves its process id, so a guarded upgrade refused.
  - Effect: Only `serve` writes `lock`; every command leaves both lock
    files as they were. `stop` never read the id, so it is unchanged.
  - Do: Nothing.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/#serving)
- **`backup` and `export parquet` take a bare directory name.**
  - Was: `backup backup-1` or `--to export-1`, a name with no `/`, was
    refused after part of it was written: the empty parent did not sync.
  - Effect: A bare name is made in the directory the command runs in.
  - Do: Remove a partial copy a refused run left behind.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/#backup)
- **The documentation pages say only what the code and the sources show.**
  - Was: A review found wrong numbers, such as PostgreSQL schema 17 for
    22, and `vcon-server stop` shown with no release.
  - Effect: Each is corrected; what is new after 0.6.0 says "from
    0.6.1", and the recording-law sources were read again.
  - Do: Nothing.
  - Docs: [Recording
    law](https://vcon-server.com/docs/recording-law/)

## [0.6.0] - 2026-12-17

### Added

- **`vcon-server migrate` brings the catalogs in the data directory up to
  date.**
  - Effect: It runs alone and prints one line for `server.sqlite` and one
    for each tenant's catalog it migrated.
  - Docs: [Command
    line](https://vcon-server.com/docs/command-line/#storage)
- **Warnings: what the draft asks with SHOULD is checked, never refused.**
  - Effect: `POST /vcons`, `PUT /vcons/{uuid}`, `vcon_store` and
    `vcon_replace` add `{"warnings": [...]}` when there are any.
  - Do: Log or show the warnings; with none, the answer is as before.
  - Docs: [Warnings](https://vcon-server.com/docs/storing-vcons/#warnings)
- **Tenant settings `unversioned_vcons` and `unlisted_members`.**
  - Effect: Each is `refuse` while unset; `accept` relaxes its rule into
    a warning for older producers.
  - Do: Set one with `PUT /tenant/settings` while producers catch up.
  - Docs: [Tenant
    administration](https://vcon-server.com/docs/tenant-administration/)
- **Tenant setting `url_fetch` and the `[url_fetch]` table: files at a
  `url` are checked.**
  - Effect: At `require`, each file is fetched from the listed hosts and
    held to its `content_hash`, its media type and its channels.
  - Do: List hosts in `url_fetch.hosts`, then set `url_fetch` for the
    tenant; failures are `url-unfetched`.
  - Docs: [Files at a
    url](https://vcon-server.com/docs/storing-vcons/#files-at-a-url)
- **`vcon::media` reads the channels of a recording; `vcon::external`
  checks a fetched file.**
  - Effect: WAV, FLAC, Ogg Opus, Ogg Vorbis and MP3 headers are read;
    `Reference::check` holds fetched bytes to the draft's rules.
  - Do: Call `read::references`, fetch each URL, then `check` it.
  - Docs: [The vcon
    library](https://vcon-server.com/docs/library/#relaxed-rules-and-warnings)
- **26 more conformance vectors in `conformance/core-05/`, 177 in all.**
  - Effect: They test `vcon`, members no draft defines, extension names,
    placeholders, attachment `start`, analysis `type`, channels, the vCon
    inside an encrypted one, and a SHOULD.
  - Do: Run them against your reader; suite core-04 runs with
    `unversioned_vcons` at `accept`.
  - Docs: [Conformance
    vectors](https://vcon-server.com/docs/conformance/)
- **A weekly upgrade and downgrade matrix of every release since 0.4.0.**
  - Effect: CI upgrades each release's data and starts the release again;
    the upgrade page states each downgrade as CI measured it.
  - Docs: [Upgrade](https://vcon-server.com/docs/upgrading/)

- **`[decryption]`: an encrypted vCon a tenant's key opens is checked.**
  - Effect: The vCon inside is held to its rules, its `uuid` and the
    tenant's checks; the ciphertext is stored as received.
  - Do: Put `<tenant id>.pem` in `key_dir`; a failure is `undecryptable`.
  - Docs: [Encrypted vCons a tenant's key
    opens](https://vcon-server.com/docs/configuration/#encrypted-vcons-a-tenant-s-key-opens)
- **`vcon-server recheck` reads every stored vCon again under the new
  rules.**
  - Effect: It reports each vCon that breaks a rule or that `convert`
    would rewrite; `--apply` stores the rewrite, audit-logged.
  - Do: Run it after the upgrade, before `--apply`, with a backup.
  - Docs: [Recheck stored
    vCons](https://vcon-server.com/docs/command-line/#recheck-stored-vcons)
- **`vcon::decrypt` opens an encrypted vCon with a recipient's key.**
  - Effect: `decrypt` returns the plaintext, zeroed when dropped; `open`
    also checks the signed vCon inside and its `uuid`.
  - Do: Use `RsaOaepKey` and `A256CbcHs512` of the `aws-lc` feature.
  - Docs: [Open an encrypted
    vCon](https://vcon-server.com/docs/library/#open-an-encrypted-vcon)

### Changed

- **Breaking: a vCon with no `vcon` member is refused, as core-05 4.1.1
  asks.**
  - Effect: `bad-version`, rule `4.1.1-present`; 0.5.0 took it when it kept
    the rules of either draft.
  - Do: Write `"vcon": "0.5.0"`, or set the tenant's `unversioned_vcons`
    to `accept`, which stores it with a warning.
  - Docs: [Storing
    vCons](https://vcon-server.com/docs/storing-vcons/#the-rules-of-the-vcon-s-draft)
- **Breaking: a member no draft defines needs `extensions`, as core-05
  4.1.3 asks.**
  - Effect: `bad-extensions`, rules `4.1.3-members`, `2.5-member-name` and
    `4.1.3-names`, at any level of a 0.5.0 vCon.
  - Do: List your extension, name members without capitals, or set the
    tenant's `unlisted_members` to `accept`.
  - Docs: [Members no draft
    defines](https://vcon-server.com/docs/storing-vcons/#members-no-draft-defines)
- **Breaking: an attachment needs `start` and an analysis `type`, in both
  drafts.**
  - Effect: `bad-attachment` and `bad-analysis`; neither member is marked
    optional, and each draft's schema requires both.
  - Do: Write both members.
- **Breaking: `encrypted-refused` may name `url_fetch` in `unchecked`.**
  - Effect: A tenant fetching files at a `url` refuses an encrypted vCon,
    which hides them, under `encrypted_vcons` at `auto`.
  - Do: Read `unchecked` as a list that may hold `url_fetch`.
  - Docs: [Encrypted
    vCons](https://vcon-server.com/docs/storing-vcons/#encrypted-vcons)
- **`Contract` accepts an intended break of a response.**
  - Effect: An entry with `"intended": "response"` in
    `contract/accepted.json` names one place of a response body and its
    change, with no proof.
  - Do: Use it only for a release that breaks clients on purpose.
  - Docs: [Stability](https://vcon-server.com/docs/stability/)
- **Breaking: a recording of two channels or more needs one `parties` entry
  per channel.**
  - Effect: `bad-dialog`, rule `4.5.4-channels`, counted from the header
    of an inline WAV, FLAC, Ogg Opus, Ogg Vorbis or MP3 body.
  - Do: Write an entry, or `null`, for each channel.
  - Docs: [Storing
    vCons](https://vcon-server.com/docs/storing-vcons/#the-rules-of-the-vcon-s-draft)
- **Breaking: a consultative call's placeholder dialog is `recording` or
  `incomplete`.**
  - Effect: `bad-dialog`, rule `4.5-consultation`, for a dialog with no
    content in a consultation session.
  - Do: Give such a placeholder one of the two types.
- **Breaking: `vcon::read::Inspection` has `warnings` and is no longer
  `Copy`.**
  - Effect: `vcon::read::inspect` refuses a vCon with no `vcon` member;
    `inspect_allowing` and `rules::Allow` relax two rules.
  - Do: Clone an `Inspection` where you copied it; pass `Allow` to
    relax.
  - Docs: [The vcon
    library](https://vcon-server.com/docs/library/#relaxed-rules-and-warnings)
- **`vcon-server convert` sets `updated_at`, as core-05 4.1.6 asks.**
  - Effect: The printed 0.5.0 vCon has `updated_at` at the second of the
    conversion; `vcon::migrate` leaves the member to its caller.
  - Do: Nothing.

### Fixed

- **`check` no longer migrates the catalogs it checks.**
  - Was: `check` brought an older `server.sqlite` or tenant catalog to the
    new schema, so the release before it could no longer open the data.
  - Effect: On an older schema `check` names the version and `migrate`,
    and every file stays as it was.
  - Do: After an upgrade run `vcon-server migrate`, then `check`.
  - Docs: [Upgrade](https://vcon-server.com/docs/upgrading/)
- **A key nearing its wrap limit is warned about before writes are
  refused.**
  - Effect: From 2^31 wraps a tenant key or the master key is logged
    once, listed by `check` and counted on `GET /metrics`.
  - Do: Rotate the key named with `rekey tenant` or `rekey master`; alert
    on `vcon_keys_past_wrap_warning` above 0.
  - Docs:
    [Operations](https://vcon-server.com/docs/operations/#key-rotation)
- **The first pull request after a release no longer fails `Contract`.**
  - Effect: A release pull request fails `Contract` while
    `contract/accepted.json` holds an entry the release holds, naming the
    edit.
  - Do: Move each named entry to `contract/refusal-proofs.json` with
    `"released_in"` in place of `"against"`.
  - Docs:
    [Stability](https://vcon-server.com/docs/stability/)

## [0.5.0] - 2026-12-16

### Added

- **Conformance vectors for core-05, in `conformance/core-05/`.**
  - Effect: 151 vCons test a reader of draft-ietf-vcon-vcon-core-05; CI
    sends each to `POST /vcons`, with the core-04 suite.
  - Do: Read `manifest.json` and run the vectors against your own reader.
  - Docs:
    [Conformance vectors](https://vcon-server.com/docs/conformance/)
- **The masked view lists the sessions and events of a 0.5.0 vCon.**
  - Effect: `view=masked` answers `sessions`, `session`, `events` and
    `event`: counts and one line each; the console and the TUI show them.
  - Do: Read the four fields; they are `null` and empty for a vCon that is
    not of 0.5.0.
  - Limit: A `session_id`, a `description` and a `button` are never
    shown; an older server sends none of the four.
  - Docs:
    [HTTP API](https://vcon-server.com/docs/http-api/#masked-view)
- **`vcon::write::ContentHash` verifies the bytes of a file: `matches`,
  `check`.**
  - Effect: Bytes fetched from a `url` are compared with its hashes, for
    SHA-512, SHA-384 and SHA-256; `ContentHash::sha512` makes a hash.
  - Do: Call `ContentHash::check` on what you fetched before you use it.
  - Limit: The server and the reader fetch no `url`; a `json` body and a
    hash beside both `url` and `body` are not compared.
  - Docs: [The vcon
    library](https://vcon-server.com/docs/library/#the-rules-of-each-draft)
- **The Lean model states 39 more rules, and judges the migration.**
  - Effect: Dates, uuids, hashes, URLs, DIDs, inline content, parties and
    redaction are modelled; the reader agrees on about 6,900 vectors.
  - Do: After a change to the model, write both vector files again; CI
    compares them.
  - Limit: Two rules of the reader, on `must_support`, are not in the
    model; SHA-512 is the one hash it computes.
  - Docs:
    [Lean model of the vCon draft](https://vcon-server.com/docs/formal-model/)
- **`vcon::read::RedactedStrings` reads the redacted strings of a vCon.**
  - Effect: `pieces` cuts a string into text and references that have an
    entry; `shown` writes `[redacted TYPE]` for each, never `orig`.
  - Do: Call `RedactedStrings::of` on a parsed vCon before you show or
    match its text.
  - Limit: A reference with no entry is text; a vCon that says `"0.4.0"`
    has no redacted strings.
  - Docs: [The vcon
    library](https://vcon-server.com/docs/library/#redacted-strings)
- **String redaction in `vcon::write`: `redact_string` and
  `redacted_segments`.**
  - Effect: A substring is replaced by `__REDACTED_REF_n` in every string of
    the vCon, with its `redacted_strings` entry, as core-05 4.1.16 says.
  - Do: Call `Vcon::redact_string`, or `identify_string` to keep `orig`;
    give a recording `Dialog::redacted_segments`.
  - Limit: Member names and base64url bodies are not searched; a substring
    before a digit is refused; segments are written in recordings only.
  - Docs:
    [The vcon library](https://vcon-server.com/docs/library/)

- **A warning on recording law at each start: `recording_law.acknowledged`.**
  - Effect: `serve` logs one `WARN` line after `serving`: you are
    responsible for determining that storing your conversations is lawful.
  - Do: Read the page it names; `recording_law.acknowledged = true` in the
    configuration then ends the line.
  - Limit: The setting does not make a recording lawful; `serve --help`
    and the console's foot name the page too.
  - Docs: [Recording
    law](https://vcon-server.com/docs/configuration/#recording-law)

- **`vcon-server convert` and `vcon::migrate`: a 0.4.0 vCon in 0.5.0 syntax.**
  - Effect: An unsigned 0.4.0 vCon is rewritten as Appendix A.1 of core-05
    describes; nothing stored changes.
  - Do: Run `vcon-server convert --config <file> <vcon file>` and send the
    line it prints with `POST /vcons`.
  - Limit: A signed or an encrypted vCon is refused, and so is a `transfer`
    dialog without `start`, `transferor`, `transferee` or `original`.
  - Docs: [Convert a 0.4.0
    vCon](https://vcon-server.com/docs/command-line/#convert-a-0-4-0-vcon)

- **A tenant setting for encrypted vCons: `encrypted_vcons`.**
  - Effect: `refuse` refuses every encrypted (JWE) vCon, `encrypted-refused`
    (422); `accept` stores each unread; `auto`, the default, is described
    under Changed.
  - Do: A tenant administrator sets it with `PUT /tenant/settings`.
  - Limit: Stored vCons are not touched; a tenant whose settings cannot be
    read is held to `refuse`.
  - Docs:
    [Storing vCons](https://vcon-server.com/docs/storing-vcons/#encrypted-vcons)
- **A count and a log line for encrypted vCons: `vcon_encrypted_vcons_total`.**
  - Effect: `GET /metrics` counts encrypted vCons stored unchecked,
    refused, skipped by a search and shown unread; each store logs that no
    lawful basis was checked.
  - Limit: The counts are one process's, from its start; the audit record
    of a store does not state the form.
  - Docs:
    [Metrics](https://vcon-server.com/docs/http-api/#metrics)

- **Bounded proofs of three decisions, checked by Kani: `scripts/kani.sh`.**
  - Effect: The scope check, the reader's form and `critical` decisions and
    a sealed blob's offsets hold for every input within stated bounds.
  - Do: Run `scripts/kani.sh install`, then `scripts/kani.sh prove`.
  - Limit: Proofs start after the JSON is read; the cipher is a model;
    blobs over 64 bytes are not covered.
  - Docs:
    [Development](https://vcon-server.com/docs/development/#proofs)

- **Mutation testing of the security-critical modules: `scripts/mutants.sh`.**
  - Effect: A weekly run lists each change to the scope check, erasure,
    key sealing, signatures and the `vcon` library that no test notices.
  - Do: Run `gh workflow run mutants.yml`; read the `surviving-mutants`
    artifact.
  - Limit: No floor and no pull-request check; `vcon-server` mutants are
    judged by its unit tests alone.
  - Docs:
    [Development](https://vcon-server.com/docs/development/#mutation-testing)

### Changed

- **A tenant that requires a content check refuses encrypted vCons.**
  - Effect: `POST /vcons`, `PUT /vcons/{uuid}`, `vcon_store` and
    `vcon_replace` answer `encrypted-refused` (422) there; the answer names
    the setting.
  - Do: Set the tenant's `encrypted_vcons` to `accept` to store them
    unchecked.
  - Limit: Applies while `analysis_sources` or `voice_metadata` is
    `require`, or `signatures.require` is `true`.
  - Docs:
    [Upgrade](https://vcon-server.com/docs/upgrading/#encrypted-vcons-that-are-refused-after-0-4-27)
- **An encrypted vCon is held to the JWE rules of core-05 alone.**
  - Effect: A header parameter in two of the protected header, `unprotected`
    and a recipient's `header` is refused, `repeated-header-parameter`,
    even with one value.
  - Do: Write each parameter once; `enc` goes in the protected header or
    `unprotected`.
  - Limit: The encrypted example of draft -04 is refused. An empty
    `encrypted_key` is stored as sent.
  - Docs:
    [Storing vCons](https://vcon-server.com/docs/storing-vcons/#encrypted-vcons)
- **An encrypted vCon's `unprotected.uuid` is read with or without hyphens.**
  - Effect: `01A07DA8C2BB…` and its hyphenated form name one vCon, filed
    under the lower-case hyphenated uuid; the stored bytes stay as sent.
  - Limit: A path, an unsigned vCon and a signed one take the hyphenated
    form only; the braced and URN forms are refused.
  - Docs:
    [Storing vCons](https://vcon-server.com/docs/storing-vcons/#encrypted-vcons)
- **`vcon::write::encrypt` leaves out an empty `encrypted_key`.**
  - Effect: A recipient whose `KeyEncrypter` returns no key has no
    `encrypted_key` member, as core-05 section 6.3.2 says.
  - Limit: Releases up to 0.4.27 wrote an empty string there.
  - Docs:
    [The vcon library](https://vcon-server.com/docs/library/)
- **Breaking: a vCon is checked against every rule of the draft its `vcon`
  names.**
  - Effect: `"0.5.0"` is held to core-05, `"0.4.0"` to core-04, none to
    either; a broken rule is 422 with `rule`, `draft`, `pointer`.
  - Do: Read what 0.5.0 refuses on the upgrade page, and fix each
    producer before you upgrade.
  - Limit: Stored vCons are not checked again; the file at a `url` is
    not fetched.
  - Docs: [What 0.5.0
    refuses](https://vcon-server.com/docs/upgrading/#what-0-5-0-refuses-that-0-4-27-stores)
- **Breaking: `redacted_strings` and redacted segments of a 0.5.0 vCon
  are checked.**
  - Effect: 422 `bad-redacted-string` for a `ref` that is missing, outside
    1 to 99999 or used twice; a segment needs `start` and `end`.
  - Do: Give each redacted substring one entry with its own `ref`; see the
    upgrade page.
  - Limit: A reference in the text is never refused; one with no entry is
    text. Stored vCons are not checked again.
  - Docs: [What 0.5.0
    refuses](https://vcon-server.com/docs/upgrading/#what-0-5-0-refuses-that-0-4-27-stores)
- **A reference to a redacted string is no longer text of the
  conversation.**
  - Effect: In a 0.5.0 vCon, search skips `__REDACTED_REF_n` with an
    entry; the masked view says `redacted`; export `full` writes
    `[redacted TYPE]`.
  - Do: Expect `[redacted TYPE]` in the `subject` and `parties` columns of
    new exports, and fewer search hits on references.
  - Limit: Stored bytes and reads do not change; `orig` is never searched
    or exported.
  - Docs: [Search](https://vcon-server.com/docs/search-text/#what-is-matched)
- **A reveal shows a redacted string as `[redacted TYPE]`.**
  - Effect: In the console and the TUI, a part of a 0.5.0 vCon shows the
    export's words for `__REDACTED_REF_n`, and never `orig`.
  - Do: Reveal the whole vCon, or download it, to see the stored text; a
    list above it names each redacted string.
  - Limit: `orig` is in the whole vCon, under the `read` scope and
    recorded as `reveal_all`; no scope covers `orig` alone.
  - Docs:
    [Console](https://vcon-server.com/docs/console/#open-a-vcon-masked)
- **Breaking: the erasure of a party follows core-05 in a 0.5.0 vCon.**
  - Effect: The new version keeps every rule of 0.5.0, is marked
    `redacted_from` and has `updated_at` set; the party's sessions lose
    `session_id`.
  - Do: Read `erased.sessions` and `erased.events` in the answer, and
    the same two lists in `party-shared`.
  - Limit: A 0.4.0 vCon is erased as before, marked `redacted`, with
    its `updated_at` as it was.
  - Docs: [Per-party
    erasure](https://vcon-server.com/docs/per-party-erasure/#a-vcon-of-0-5-0)
- **`analysis_sources` takes the four sources of core-05 in a 0.5.0
  vCon.**
  - Effect: Under `require`, an analysis with a `vendor` that names
    `sessions`, `attachment` or `analysis` is stored; before, only
    `dialog` was a source.
  - Do: Nothing for a vCon whose analyses name a `dialog`.
  - Limit: In a 0.4.0 vCon only `dialog` is a source; an analysis that
    names itself is unsourced.
  - Docs: [Storing
    vCons](https://vcon-server.com/docs/storing-vcons/#a-source-for-each-insight)
- **Breaking: `voice_metadata = require` asks a 0.5.0 vCon to list
  `voice_signal` in `extensions`.**
  - Effect: 422 `voice-unspecified` when a dialog has `voice_signal` and
    `extensions` does not list it.
  - Do: Write `"extensions": ["voice_signal"]` in each 0.5.0 vCon that
    uses the convention.
  - Limit: A 0.4.0 vCon is not asked; a party's `voice_speaker` alone
    is not read; the setting is off unless a tenant sets it.
  - Docs: [Voice
    signal](https://vcon-server.com/docs/voice-signal/#what-the-server-checks)
- **The masked view names the dialogs of a 0.5.0 vCon by core-05's
  types.**
  - Effect: A `transfer` dialog of a 0.5.0 vCon is `other type`, and the
    empty Dialog Object is `empty`.
  - Do: Nothing; a 0.4.0 vCon is shown as before.
  - Docs:
    [HTTP API](https://vcon-server.com/docs/http-api/#masked-view)
- **Breaking: a body with `uuid` alone, or with the members of two forms,
  is refused.**
  - Effect: `no-form` without `parties`, `dialog`, `analysis`,
    `attachments`, `sessions` or `events`; `ambiguous-form` when a signed
    or encrypted pair has one.
  - Do: Send `"parties": []` in an unsigned vCon that has none of the six
    members yet.
  - Docs: [Storing
    vCons](https://vcon-server.com/docs/storing-vcons/#what-is-checked)
- **Breaking: `vcon::read::inspect` refuses with `Rejection::Rule`;
  `vcon::rules` lists the rules.**
  - Effect: 115 rules of core-05 and 68 of core-04, each with its
    section's id, its sentence and a JSON Pointer to the fault.
  - Do: Match `Rejection::Rule` beside the other refusals; call
    `rules::check` to judge a parsed vCon.
  - Limit: The rules are on an unsigned vCon and the one inside a signed
    vCon; an encrypted vCon is not read.
  - Docs: [The vcon
    library](https://vcon-server.com/docs/library/#the-rules-of-each-draft)

- **Every script, page and schema file names its licence and holder.**
  - Effect: Python, shell, JavaScript, SQL, HTML, CSS and other source
    files open with the SPDX lines the Rust files carry; a test refuses one
    without.
  - Limit: The CI image Dockerfiles, test fixtures and the two queries
    copied from CodeQL carry none.

- **Breaking: `vcon::write` writes core-05's syntax, `"vcon": "0.5.0"`, with a
  new API.**
  - Effect: Sessions, events, `redacted_from`, `amended_from` and the empty
    Dialog Object are written; `extensions` lists every extension used.
  - Do: Port each caller with the table on the library page: `Session`,
    `Event`, `set_redacted_from`, `set_member(extension, name, value)`.
  - Limit: No alias for the 0.4.27 API and no 0.4.0 output.
  - Docs:
    [The vcon library](https://vcon-server.com/docs/library/)
- **A signed or encrypted vCon must follow the JOSE rules of its draft.**
  - Effect: Storing refuses (422) a signature with no `x5c` or `x5u` or no
    `alg`; in a 0.5.0 vCon also `alg` `none` and a repeated parameter.
  - Do: Give each signature `alg`, a `protected` member and a chain in
    `header`; an encrypted vCon names `alg` and `enc`.
  - Limit: Stored vCons are read as before. Malformed `signatures` answer
    `bad-jws`, not `bad-payload`; an encrypted vCon without `unprotected`
    answers `bad-jwe`.
  - Docs:
    [Storing vCons](https://vcon-server.com/docs/storing-vcons/)

- **The notice on recording law opens every page of the site and the README.**
  - Effect: It stands above the home page's hero, in a strip and the top
    navigation of every page, and in an alert block of the README.
  - Do: Read it before you store conversations; each page that stores,
    copies or moves them repeats it under its title.
  - Docs: [Recording and data-protection
    law](https://vcon-server.com/docs/recording-law/)
- **The documentation cites draft -05 of the vCon core, and says how far.**
  - Effect: The standards page lists what of -05 is followed and what is
    not; the voice-signal page cites -05 sections.
  - Limit: Nothing decrypts, no file at a `url` is fetched, and a stored
    vCon is not checked again.
  - Docs:
    [Standards](https://vcon-server.com/standards/)
- **The listeners pick the strongest key-exchange group a client offers.**
  - Effect: A client with X25519MLKEM768 anywhere in its list gets it; one
    without it gets secp384r1 before X25519 or secp256r1.
  - Limit: A classical client that sent an X25519 share, as OpenSSL 3.4
    does, pays one more round trip.
  - Docs:
    [Post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/)

### Fixed

- **Documentation that had fallen behind the code.**
  - Effect: The scope tables list the consent, renew, erase-party, search
    and checkpoint routes; the roadmap says per-party erasure is built.
  - Docs:
    [Tenants and keys](https://vcon-server.com/docs/tenants-and-keys/)

### Removed

- **The Patreon link, from the site's footer and the README.**
  - Effect: "Support the project" names GitHub Sponsors only.
  - Do: Support the project at <https://github.com/sponsors/NormB>.

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Changed

- **A vCon's dates, indices, hashes and URLs are checked before it is
  stored.**
  - Effect: A date that is not RFC 3339, an index past its array, a `url`
    that is not https or has no `content_hash` is refused 422.
  - Do: Nothing for a vCon that follows its draft; any other is answered
    with the rule's id and the place.
  - Limit: The `content_hash` of a file at a `url` is checked for its
    form only; a stored vCon is not checked again.
  - Docs: [Storing
    vCons](https://vcon-server.com/docs/storing-vcons/#the-rules-of-the-vcon-s-draft)
- **A `content_hash` beside an inline body is compared with the body.**
  - Effect: 422 `bad-content`, rule `2.4.2-inline`, for a SHA-512,
    SHA-384 or SHA-256 hash that is not the hash of the body.
  - Do: Send the hash of the decoded bytes of a `base64url` body, of the
    text of a `none` body, or no hash.
  - Limit: A `json` body, another algorithm and a file at a `url` are not
    compared; stored vCons are not checked again.
  - Docs: [Storing
    vCons](https://vcon-server.com/docs/storing-vcons/#the-rules-of-the-vcon-s-draft)

## [0.4.27] - 2026-12-14

### Added

- **A Lean model of the vCon core draft -05, with proofs: `formal/lean`.**
  - Effect: 74 structural rules of an unsigned 0.5.0 vCon are stated in
    Lean 4 with checked proofs; about 3,500 vectors compare the reader.
  - Limit: A model, not the reader: the reader still checks five of the
    rules; no JOSE, media or string syntax.
  - Docs:
    [Lean model of the vCon draft](https://vcon-server.com/docs/formal-model/)

- **A page on recording and data-protection law, and a home-page notice.**
  - Effect: The rules for recording and keeping conversations, by
    jurisdiction, each with its source; not legal advice.
  - Do: Determine that capturing and storing your conversations is lawful
    where you and each party are.
  - Limit: Laws change, and many jurisdictions are not covered; the
    server's features are tools, not compliance.
  - Docs: [Recording and data-protection
    law](https://vcon-server.com/docs/recording-law/)

- **Signed vCons verify with `RS256`, and with `alg` in either header.**
  - Effect: `signatures.trusted_keys` takes `RSA` keys; `alg` and `kid` are
    read from the protected header or `header`, as core-05 6.2.2 allows.
  - Do: Add the signer's `RSA` public key, 2048 to 8192 bits, to the JWK
    Set and restart.
  - Limit: A signature object with no `header`, or with a name in both
    headers, never verifies.
  - Docs:
    [Signed vCons](https://vcon-server.com/docs/configuration/#signed-vcons)

### Changed

- **`vcon::write` signs with `alg` in the protected header and refuses `none`.**
  - Effect: A signature covers its own `alg`, as core-05 section 6.2.2
    advises; `header` keeps `x5c` or `x5u` and `uuid`.
  - Do: Read `alg` from the protected header of a vCon this library signed.
  - Limit: A signed vCon's bytes differ from 0.4.26's; a signer whose `alg`
    is `none` fails with `WriteError::AlgNone`.
  - Docs:
    [The vcon library](https://vcon-server.com/docs/library/)

## [0.4.26] - 2026-12-14

### Added

- **The draft's recommended algorithms in the `vcon` library: `aws-lc`.**
  - Effect: `vcon::write` signs with RS256 and encrypts with RSA-OAEP and
    A256CBC-HS512 through `Rs256`, `RsaOaep` and `A256CbcHs512`.
  - Do: Turn on the `vcon` crate's `aws-lc` feature; load keys from PKCS #8
    and SubjectPublicKeyInfo DER.
  - Limit: Off by default; RSA keys of 2048 to 8192 bits; reading verifies
    and decrypts nothing, as before.
  - Docs:
    [The vcon library](https://vcon-server.com/docs/library/)
- **Conformance vectors for the vCon core draft: `conformance/core-04/`.**
  - Effect: 31 valid and invalid vCons, each citing its section, with a
    `manifest.json` that any implementation can run; CI runs them here.
  - Limit: The three forms, gzip, uuid, created_at and critical only; three
    invalid vectors are still stored, and the page lists them.
  - Docs:
    [Conformance vectors](https://vcon-server.com/docs/conformance/)

- **Find and redo what a restore undid: `audit erasures-missing`.**
  - Effect: Lists the erasures, deletions, key revocations and exports made
    after a backup that a restored data directory misses.
  - Do: Export the tenant's log before restoring, run the command with the
    server stopped, and add `--apply` to erase again.
  - Limit: Only erasures are redone; a record with no `fingerprint` needs
    `--trust-index`, and a shared part `--erase-shared`.
  - Docs:
    [Back up and restore](https://vcon-server.com/docs/backup-and-restore/)

- **`audit erasures-missing` checks the export's hash chain first.**
  - Effect: A changed, cut or foreign export is refused before use; a
    fingerprint refusal is recorded as `erase_party` 409 by `restore`.
  - Limit: An export cut at its end cannot be told from a shorter log.
  - Docs:
    [Back up and restore](https://vcon-server.com/docs/backup-and-restore/)

- **The fingerprint of the erased party in the `erase_party` record.**
  - Effect: An erasure's record states an HMAC of the party it erased,
    under a key derived from the tenant key.
  - Do: Verify exported logs with this build.
  - Limit: An earlier verifier reports a break at the first such record;
    rotating the tenant key changes the fingerprint's key.
  - Docs:
    [Audit log records](https://vcon-server.com/docs/audit-log-records/)

- **Metrics for erasures and purges: `GET /metrics`.**
  - Effect: Prometheus text format: erasures by outcome, and each tenant's
    purges, those rotated and those awaiting a key rotation.
  - Do: Make a scraper's key with `key create --operator --scope metrics`;
    it reaches this route and no admin route or vCon.
  - Limit: Erasure counts are per process; purge counts are read at most
    once a minute; release 0.4.25 cannot open the data this release has
    opened.
  - Docs: [Metrics](https://vcon-server.com/docs/http-api/#metrics)

- **A how-to: store the calls sipnab captures.**
  - Effect: sipnab's capture and `--vcon-forward` forwarder under systemd,
    with a key that may only write, a test call, and the vCon read back.
  - Docs: [Store sipnab's calls](https://vcon-server.com/docs/sipnab/)

### Changed

- **Every Rust source file names its licence and copyright holder.**
  - Effect: Each `.rs` file opens with SPDX lines for MIT OR Apache-2.0
    and The vcon-server contributors; a test refuses a file without them.

- **A how-to takes the server off a host, and says what stays.**
  - Effect: Stop the server, remove the program, unit and service account;
    the data, master key and backups stay until removed on purpose.
  - Docs: [Uninstall vcon-server](https://vcon-server.com/docs/uninstall/)

- **The site publishes a security.txt (RFC 9116).**
  - Effect: `/.well-known/security.txt` names the private report form and
    the security policy; the site check fails 30 days before it expires.
  - Docs:
    [Security](https://vcon-server.com/docs/security/#reporting-a-vulnerability)

- **The backup how-to restores a server whose objects are in a bucket.**
  - Effect: A step takes the `[storage]` tables out before the restored
    server starts; CI runs it with MinIO, and with Parquet storage on RustFS.
  - Docs: [Back up and
    restore](https://vcon-server.com/docs/backup-and-restore/#restore-the-data-directory)

- **Upgrading from 0.4.25: the catalogs move to schema version 17,
  PostgreSQL to schema version 22.**
  - Effect: Each audit log gains a column for an erasure's fingerprint,
    empty for every record there is; no row changes.
  - Do: Stop every server and back up the data directory, and on
    PostgreSQL the database; there, run `vcon-server migrate` with 0.4.26
    before any server starts.
  - Limit: Release 0.4.25 and earlier refuse a catalog or database that
    0.4.26 has opened.
  - Docs: [From 0.4.25 to
    0.4.26](https://vcon-server.com/docs/upgrading/#from-0-4-25-to-0-4-26)

### Fixed

- **`vcon_erase_party_total` counts the answers to a key that may delete.**
  - Effect: Any other request is answered as before and not counted.
  - Docs: [Metrics](https://vcon-server.com/docs/http-api/#metrics)

### Security

- **This release contains security fixes. Please update.**
  - Effect: The latest release contains the current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

## [0.4.25] - 2026-12-12

### Added

- **A how-to: erase one party's data from a stored vCon.**
  - Effect: Every step of an erasure, a shared dialog's refusal and the
    key rotation that completes the purge included, with its output.
  - Docs:
    [Erase one party's data](https://vcon-server.com/docs/erase-party/)

## [0.4.24] - 2026-12-12

### Added

- **Erase one party's data: `POST /vcons/{uuid}/erase-party`.**
  - Effect: A new version holds a placeholder for the party, and every older
    version of the vCon is destroyed with its key, in one commit.
  - Do: Send `{"party": 0}` with `If-Match` and a `delete` key; add
    `"shared": "erase"` to erase a part another party shares.
  - Limit: Signed, encrypted, amended and held vCons are refused; backups
    keep the data; a file at a `url` stays; no MCP tool.
  - Docs:
    [Per-party erasure](https://vcon-server.com/docs/per-party-erasure/)

## [0.4.23] - 2026-12-10

### Added

- **The purpose of a read and the signer of a store in the audit record.**
  - Effect: A read's `purpose` and a signed store's `signer` (`kid`, `alg`,
    `check`) are stated in their audit records.
  - Do: Verify exported logs with this build; `check` shows once trusted
    keys are set, whether or not `require` is on.
  - Limit: An earlier verifier reports a break at the first such record;
    the masked view shows only the claimed signer.
  - Docs:
    [Audit log records](https://vcon-server.com/docs/audit-log-records/)

- **An opt-in check of signed vCons: `signatures.require = true`.**
  - Effect: A signed vCon that no key in `signatures.trusted_keys` signed is
    refused with `bad-signature` (422); unsigned vCons are not affected.
  - Do: Put the public keys in a JWK Set file and name it in `[signatures]`;
    the key set is read at start.
  - Limit: Off by default; `ES256`, `ES384` and `EdDSA` only; the outermost
    signature layer; a vCon already stored is read as before.
  - Docs: [Signed vCons](https://vcon-server.com/docs/configuration/)

- **A page on which guardrails of the vCon Foundation paper the server meets.**
  - Effect: It maps the paper's guardrails to the masked view, the audit
    log and retention, and lists what the server does not do yet.
  - Docs: [Governed memory](https://vcon-server.com/docs/governed-memory/)

- **A consent record for each vCon: set, read and revoke it by uuid.**
  - Effect: `PUT`, `GET` and `DELETE /vcons/{uuid}/consent` keep what a vCon
    may be read for beside it; each call is recorded.
  - Do: Set a record with a `write` key, read it with `read`; revoking
    keeps the record and sets `revoked_at`.
  - Limit: A purge removes the record with the vCon. A tenant that does not
    set `consent_required` reads as before.
  - Docs:
    [Consent records](https://vcon-server.com/docs/http-api/#consent-records)

- **A tenant setting `consent_required`: a read of a vCon names its purpose.**
  - Effect: With it on, `GET /vcons/{uuid}` needs a `Purpose` header the
    vCon's consent record lists, or is refused (400 or 403).
  - Do: Set `consent_required` to `true` with `PUT /tenant/settings`, and
    give each vCon a record; `summary` allows `?view=masked` alone.
  - Limit: Off by default. Legal, list and search are not asked; other
    servers follow in 10 seconds.
  - Docs:
    [Reading under consent](https://vcon-server.com/docs/http-api/)

- **A `purpose` for MCP `vcon_get`; the console and terminal UI ask for one.**
  - Effect: A tenant that requires consent can read a vCon through MCP,
    the console and the terminal UI; each refusal is shown in words.
  - Do: Give `vcon_get` a `purpose`; the console and terminal UI prompt for
    one when refused, and `c` or **Show consent record** shows the record.
  - Limit: No MCP tools set or read a consent record.
  - Docs: [Reading under consent](https://vcon-server.com/docs/http-api/)

- **A tenant setting that refuses insights with no source: `analysis_sources`.**
  - Effect: With `require`, a vCon whose `analysis` entry lacks `dialog` or
    `vendor` is refused at store, `analysis-unsourced` (422); recorded.
  - Do: A tenant administrator sets `analysis_sources` to `require` with
    `PUT /tenant/settings`; `off` is the default.
  - Limit: Only the form of `dialog` and `vendor`, not what an insight says;
    an encrypted vCon is not checked; stored vCons are not.
  - Docs: [Storing vCons](https://vcon-server.com/docs/storing-vcons/)

- **`vcon::read::sourcing`: whether a vCon's insights name their source.**
  - Effect: It reads an unsigned or signed vCon and answers `Sourced`,
    `Unsourced` or, for an encrypted one, `Unreadable`.
  - Limit: A signed vCon is read, not verified.

- **A tenant setting that expires live vCons: `live_retention`.**
  - Effect: With a period set, the sweep deletes a live vCon that long after
    its latest store, renewal or change of the setting; recorded `expire`.
  - Do: A tenant administrator sets `live_retention` to `7y`, `18m` or
    `90d` with `PUT /tenant/settings`; `off` is the default.
  - Limit: Nothing expires until one full period after it is set; a held
    vCon never does; a change applies at the next sweep.
  - Docs:
    [Retention](https://vcon-server.com/docs/retention-and-holds/#expiry-of-live-vcons)

- **A route to renew a live vCon: `POST /vcons/{uuid}/renew`.**
  - Effect: It starts the vCon's `live_retention` period again; no new
    version, the same `ETag`; recorded as `renew`.
  - Do: Call it with a `write` key; an unknown uuid is 404, a deleted or
    expired one 410.
  - Docs:
    [Renewing a vCon](https://vcon-server.com/docs/http-api/#renewing-a-vcon)

- **A tenant setting that refuses audio with no codec: `voice_metadata`.**
  - Effect: With `require`, a vCon whose audio recording lacks a codec and a
    sampling rate in `voice_signal` is refused, `voice-unspecified` (422).
  - Do: A tenant administrator sets `voice_metadata` to `require` with
    `PUT /tenant/settings`; `off` is the default.
  - Limit: Codec and rate as written, not as true; the speaker is not
    checked; stored and encrypted vCons are not.
  - Docs:
    [Voice signal and speaker](https://vcon-server.com/docs/voice-signal/)

- **A convention for a recording's signal and who spoke, apart from the line.**
  - Effect: `voice_signal` on a dialog holds codec and sampling rate; a
    party's `voice_speaker` keeps the speaker apart from its `tel` or `sip`.
  - Limit: The project's own extension, not registered; the draft has no
    such fields.
  - Docs:
    [Voice signal and speaker](https://vcon-server.com/docs/voice-signal/)

- **`vcon::read::voice`: whether a vCon's audio recordings name their signal.**
  - Effect: It reads an unsigned or signed vCon and answers `Specified`,
    `Unspecified` or, for an encrypted one, `Unreadable`.
  - Limit: A signed vCon is read, not verified.

### Changed

- **Upgrading from 0.4.22: the catalogs move to schema version 16,
  PostgreSQL to schema version 21.**
  - Effect: Each catalog gains columns for the consent record, the renewal
    time and an audit record's purpose and signer; no row changes.
  - Do: Stop every server and back up the data directory, and on
    PostgreSQL the database; there, run `vcon-server migrate` with 0.4.23
    before any server starts.
  - Limit: 0.4.22 refuses data 0.4.23 opened and `[signatures]`; its
    verifier breaks at a `leaf` with a purpose or signer.
  - Docs: [From 0.4.22 to
    0.4.23](https://vcon-server.com/docs/upgrading/#from-0-4-22-to-0-4-23)

## [0.4.22] - 2026-12-04

### Added

- **A guide to the post-quantum key exchange and how to check it.**
  - Effect: It lists each TLS connection's key exchange, what stays
    classical and where CNSA 2.0 differs, and checks the agreed group.
  - Docs: [Post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/)

- **An opt-in CNSA 2.0 TLS profile: `tls.profile = "cnsa2"`.**
  - Effect: Every connection is TLS 1.3 with TLS_AES_256_GCM_SHA384,
    ML-KEM-1024 and ML-DSA-87 only, with no fallback; a refusal names the
    requirement.
  - Do: Install ML-DSA-87 certificates first; give clients `tls_profile`
    or `--tls-profile`.
  - Limit: Refuses S3 and therefore a PostgreSQL catalog; no OCSP or
    revocation checks; the default stays `hybrid`.
  - Docs: [CNSA 2.0 TLS profile](https://vcon-server.com/docs/cnsa2-tls/)

### Changed

- **Upgrading from 0.4.21 is the binary alone.**
  - Effect: No catalog or database change; 0.4.21 opens the same data if
    you go back, once `tls.profile` is out of the configuration.
  - Docs: [From 0.4.21 to
    0.4.22](https://vcon-server.com/docs/upgrading/#from-0-4-21-to-0-4-22)

### Fixed

- **A tenant restored from an older copy is now answered `audit-rolled-back`.**
  - Was: Requests to a tenant whose catalog was put back from an older copy
    got 503 `unavailable`, as when a tenant cannot be opened.
  - Effect: The vCon routes, `GET /key`, `GET /openapi.json` and `/mcp`
    answer 503 `audit-rolled-back`, so a client knows the operator must put
    back the newest copy.
  - Docs:
    [audit-rolled-back](https://vcon-server.com/problems/audit-rolled-back/)

- **Security pages now state the cryptography, audit logs and keys as built.**
  - Effect: They name the catalogs' SQLCipher cipher, the signed
    checkpoints, key expiry and rates, and the key-wrapping interface.
  - Docs: [Security](https://vcon-server.com/docs/security/)

## [0.4.21] - 2026-12-04

### Changed

- **Upgrading from 0.4.20 is the binary alone.**
  - Effect: No catalog, database or configuration change; 0.4.20 opens
    the same data if you go back.
  - Docs: [From 0.4.20 to
    0.4.21](https://vcon-server.com/docs/upgrading/#from-0-4-20-to-0-4-21)

- **Seven features with no known user are frozen: fixes only, no new work.**
  - Effect: The PostgreSQL preview, terminal UI, MCP server, console,
    Parquet export, scale harness and client examples get fixes only.
  - Do: To ask for new work on one, open an issue that says how you use it.
  - Docs: [Feature status](https://vcon-server.com/docs/status/#feature-status)

### Fixed

- **A purge waits at most 5 seconds for the readers of a tenant's catalog.**
  - Effect: The wait ends after that or at a stop; the write-ahead log's
    checkpoint is then left to the next purge or start, with a warning.
  - Docs:
    [Retention and holds](https://vcon-server.com/docs/retention-and-holds/)

### Security

- **The log names each key-exchange group the listeners agree on.**
  - Effect: The first TLS connection to agree on each group since the start
    is logged once at info, so a classical connection shows.
  - Docs: [Post-quantum key
    exchange](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#post-quantum-key-exchange)
- **The Rust client example prefers the X25519MLKEM768 key exchange.**
  - Effect: Built on its own, `clients/rust` offers X25519MLKEM768 first, as
    the server and its other clients already did.
  - Limit: TLS 1.2, and a peer without X25519MLKEM768, still use a
    classical group such as X25519.
  - Docs: [Post-quantum key
    exchange](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#post-quantum-key-exchange)

## [0.4.20] - 2026-12-03

### Added

- **Two settings close idle tenants' Stores and drop their keys.**
  - Effect: `key_wrap.idle_close_after` closes a Store unused that long;
    past `key_wrap.max_open_tenants`, the least recently used closes.
  - Limit: Off unless configured; a Store a request holds is never closed
    under it.
  - Docs:
    [Bound the open tenants](https://vcon-server.com/docs/bound-open-tenants/)
- **Library: `Tenants::close_idle` closes the Stores past `CacheBounds`.**
  - Effect: `Tenants::set_cache_bounds` sets the bounds; `close_idle`
    answers `Closed`, which counts the closes whose sync failed.
- **Request rates for each key and each tenant, `[limits.rate]`.**
  - Effect: A key or tenant past its rate is refused 429 `rate-limited`,
    with `Retry-After`, before the request's body is read.
  - Limit: Off unless configured; each server of a database counts its own
    requests.
  - Docs: [Tenant limits](https://vcon-server.com/docs/tenant-limits/)
- **A storage quota for each tenant, `[limits.quota]`.**
  - Effect: A store or replace past a tenant's bytes or vCons is refused 507
    `quota-exceeded`, keeps nothing, and `check` reports each tenant's usage.
  - Limit: Off unless configured; deleted vCons count until they are purged.
  - Docs: [Tenant limits](https://vcon-server.com/docs/tenant-limits/)
- **An operator sets one tenant's own rates and quota.**
  - Effect: `tenant limits` and `PUT /admin/tenants/{id}/limits` set them;
    `GET /tenant/usage` shows a tenant its usage.
  - Limit: Another server takes a change within about 10 seconds.
  - Docs: [Tenant limits](https://vcon-server.com/docs/tenant-limits/)
- **A session's requests take from its tenant's rate.**
  - Effect: A session past its tenant's rate is refused 429 `rate-limited`
    and keeps its cookie.
  - Docs: [Tenant limits](https://vcon-server.com/docs/tenant-limits/)
- **Search a tenant's vCon text in a time window, with nothing indexed.**
  - Effect: `POST /vcons/search` and the MCP tool `vcon_search` name the
    vCons whose parties, subject, dialog or analysis hold a text.
  - Do: Add `[search]` with `enabled = true` to the configuration and
    restart; a key needs the `read` scope.
  - Limit: Each call scans at most 1,000 vCons of a 31-day window by
    default, and a key makes 6 searches a minute.
  - Docs: [Search vCon text](https://vcon-server.com/docs/search-text/)
- **Every audit record is a leaf of its log's hash tree.**
  - Effect: `audit export` and `GET /audit` lines carry `n`, `leaf`,
    `counted` and `closes`; a change to a record changes its leaf.
  - Limit: Records written before the upgrade have no place; the first
    record after it, `audit_chain_start`, counts them.
  - Docs: [Audit log
    records](https://vcon-server.com/docs/audit-log-records/)
- **Each audit log gets signed checkpoints, checked again at every start.**
  - Effect: `GET /audit/checkpoints` and `GET /audit/checkpoint-keys`, and
    their `/admin/audit/` twins, serve the checkpoints and the keys that
    sign them.
  - Do: Set `[audit.anchor] file` to a path outside `data_dir` to keep each
    server checkpoint where a restored data directory cannot change it.
  - Limit: A tenant whose catalog was put back from an older copy is refused
    with `audit-rolled-back`; `vcon-server check` names it.
  - Docs: [HTTP
    API](https://vcon-server.com/docs/http-api/#checkpoints-and-signing-keys)

### Changed

- **Upgrading from 0.4.19: the catalogs move to schema version 13,
  PostgreSQL to schema version 18.**
  - Effect: Catalogs hold each tenant's storage counter and limits and each
    new audit record's place and leaf; the next audit count starts a new
    record.
  - Do: Stop every server and back up the data directory, and on
    PostgreSQL the database; there, run `vcon-server migrate` with 0.4.20
    before any server starts.
  - Limit: Release 0.4.19 and earlier refuse data 0.4.20 has opened; the
    backup is the way back.
  - Docs: [From 0.4.19 to
    0.4.20](https://vcon-server.com/docs/upgrading/#from-0-4-19-to-0-4-20)
- **`--config`, the server configuration file, goes before or after a command.**
  - Effect: `vcon-server --config f.toml --help` works; a file of the wrong
    kind, or none, is refused with the flag to use.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/)
- **`mcp` and `tui` take their client file with `--client`.**
  - Effect: `vcon-server mcp --client mcp.toml`; `--config` on `mcp` and
    `tui` still works in this release and prints a warning.
  - Do: Replace `--config` with `--client` on `mcp` and `tui` command lines,
    including an agent's MCP settings; a later release refuses it.
  - Docs: [Command line](https://vcon-server.com/docs/command-line/)
- **rmcp goes from 3.9.0 to 3.12.0, without its `chrono` feature.**
  - Effect: chrono (RUSTSEC-2026-0543, unmaintained) reaches the build only
    through parquet, which still requires it.
  - Do: Code that uses the library builds with rmcp 3.12.0 or later, which
    the crate now requires.
- **A store or replace on a data directory waits for one disk sync, not two.**
  - Effect: Each tenant key's wraps are counted 64 at a time, so most
    writes skip the sync of their first commit.
  - Limit: A crash or restart leaves up to 63 wraps per server counted and
    never made, so a tenant key reaches its rotation limit sooner.
  - Docs: [Durability](https://vcon-server.com/docs/durability/)
- **A list page costs about 90% fewer allocations and 40% fewer instructions.**
  - Effect: `GET /vcons` writes its page straight into one buffer; the
    answer is the same, byte for byte.
- **The server gives SQLite a page cache of 1.1 MiB at start.**
  - Effect: The catalogs' pages no longer grow the memory allocator's heap
    while requests run.
  - Do: Add 1.1 MiB to a finite `LimitMEMLOCK`.
  - Limit: Past 256 cached pages, SQLite takes memory from the allocator as
    before.
  - Docs:
    [Locked memory](https://vcon-server.com/docs/operations/#locked-memory)
- **The locked-memory formula counts the S3 and PostgreSQL clients' threads.**
  - Effect: Each adds up to 10 threads, which the formula left out before.
  - Do: Add 22 MiB for each to a finite `LimitMEMLOCK`.
  - Docs:
    [Locked memory](https://vcon-server.com/docs/operations/#locked-memory)

### Fixed

- **A tenant catalog from a newer release is named with its schema version.**
  - Was: `check`, a refused start and a command on the tenant said only
    `Io`, as 0.4.16's `check` did on a data directory 0.4.17 had upgraded.
  - Effect: They say `schema version 11 is not one this build knows`, and
    the server logs the version for a request to the tenant.
  - Docs: [Upgrade](https://vcon-server.com/docs/upgrading/)
- **An audit count past the largest number a record holds is refused.**
  - Effect: The count is refused and the record keeps the count it had, as
    with the PostgreSQL catalog.
- **A stop waits for one item of a purge sweep or pack run.**
  - Was: A stop waited until the sweep or pack run had finished the whole
    tenant it was on, however many versions or objects that held.
  - Effect: The run ends after the version, pack file or object under way;
    the rest waits for the next run.
  - Docs: [Stopping](https://vcon-server.com/docs/operations/#stopping)
- **A catalog that holds tables but reads schema version 0 is refused.**
  - Was: It was taken for a new catalog, and opening it failed with `table
    ... already exists`.
  - Effect: The refusal names the file and its cause, and nothing is
    written to the file.
- **On PostgreSQL, the rotation warning and `check` judge by the database's
  clock.**
  - Was: Both judged times the database's clock wrote against the host's
    clock, so a host clock set days apart changed their verdicts.
  - Effect: A host's clock no longer changes either verdict; a data
    directory keeps this process's clock, as before.
- **`limits.blocking_threads` bounds the threads and their locked memory.**
  - Effect: `serve` runs at most that many blocking threads, 128 unless set,
    and two malloc arenas; 256 clients locked under 0.5 GB.
  - Do: To lock less, lower `limits.blocking_threads` and `limits.workers`;
    a finite `LimitMEMLOCK` can now be computed.
  - Docs:
    [Locked memory](https://vcon-server.com/docs/operations/#locked-memory)
- **`POST /console/csp-report` refuses reports whose items are not objects.**
  - Effect: A reports body such as `[[null, null]]` is answered 400, as
    openapi.json says; a browser's reports are objects and still get 204.
- **openapi.json now states rules the server already applied.**
  - Effect: Clients and fuzzers see the limits of `after`, cursors,
    retention, `If-Match`, vCon JSON bodies, the /mcp Accept header and null
    key expiry fields.
  - Docs: [HTTP API](https://vcon-server.com/docs/http-api/)
- **`GET /vcons` takes a `since` or `until` past 2262 or before 1677.**
  - Was: Such a time, valid RFC 3339, was answered 400 bad-query.
  - Effect: It bounds the list as it says: a `since` past 2262 lists
    nothing, an `until` past it bounds nothing.
- **`POST /mcp` answers 400 to JSON that is no JSON-RPC message.**
  - Was: It answered 415, which says the body is not application/json.
  - Effect: 415 is left for a body of another media type.
- **An internal error in one read is answered with an error.**
  - Effect: So are the reads recorded with it, and the tenant goes on serving.
- **A refusal given before the body is read says the connection ends.**
  - Was: After a 401, 403, 413 or 429 to a request with a body, the next
    request on that HTTP/1.1 connection could get a disconnect error.
  - Effect: Such an answer carries `Connection: close`, so the client opens
    a new connection for its next request.
- **A client still sending a refused body now reads the answer.**
  - Was: A body still arriving at the answer could be cut off by a reset,
    so the client never saw the 401, 403, 413 or 429.
  - Effect: The server reads and drops the rest, up to `limits.body` bytes
    and 5 seconds, then closes the connection cleanly.
  - Docs: [Configuration](https://vcon-server.com/docs/configuration/)

## [0.4.19] - 2026-11-27

### Added

- **Library: a `Backend` trait lets a key backend wrap the root key.**
  - Effect: `BackendWrap` wraps each tenant key under a key of its own,
    which the backend wraps; a start refuses a registry under a backend.
  - Limit: No key backend ships yet.
- **`rekey master --to-backend file` moves the registry root to a key file.**
  - Effect: Every tenant key, a pending one too, moves under the new file,
    and the line says whether this run moved them.
  - Limit: This release moves keys only to a master key file; it refuses the
    other backend names before it reads anything.
  - Docs: [Command
    line](https://vcon-server.com/docs/command-line/#key-rotation)
- **A `[key_wrap]` table names the root key's backend and the unwraps at once.**
  - Effect: A start unwraps the tenant keys `key_wrap.start_parallel` at a
    time, 8 unless configured.
  - Limit: `key_wrap.backend` takes only `file`, the master key file; a start
    refuses any other name.
  - Docs:
    [Configuration](https://vcon-server.com/docs/configuration/)
- **On-disk format `key-wrap` version 1 records a key a key backend wrapped.**
  - Effect: A reader knows which backend and key opens a wrapped key before
    it asks any backend.
  - Limit: This release writes none; the other backends come in later
    releases.
  - Docs: [On-disk formats](https://vcon-server.com/docs/on-disk-format/)

### Changed

- **Upgrading from 0.4.18: the catalogs move to schema version 11,
  PostgreSQL to schema version 16.**
  - Effect: A tenant can record a key that a key backend wrapped; every
    tenant there is stays under the master key file.
  - Do: Stop every server and back up the data directory, and on
    PostgreSQL the database; there, run `vcon-server migrate` with 0.4.19
    before any server starts.
  - Limit: Release 0.4.18 and earlier refuse data 0.4.19 has opened; the
    backup is the way back.
  - Docs: [From 0.4.18 to
    0.4.19](https://vcon-server.com/docs/upgrading/#from-0-4-18-to-0-4-19)
- **Library: `KeyWrap::wrap` returns `Wrapped`; `unwrap` takes a key's KEK.**
  - Effect: `Wrapped` holds the wrapped key and its key-encryption key,
    `None` from `FileWrap`; `unwrap` takes the row's key-encryption key.
  - Do: An implementation of `KeyWrap` from 0.4.18 returns `Wrapped` and
    takes the new argument; `FileWrap` callers pass `None`.
- **Library: `Command::RekeyMaster` has a new field, `to_backend`.**
  - Effect: Code that builds or matches the variant names `to_backend`,
    and a match on `CommandError` handles `BackendLater` and
    `NoSuchBackend`.
  - Do: Write `to_backend: None` where code builds `Command::RekeyMaster`
    for a master key rotation.

### Fixed

- **A server with local object storage shares disk syncs between requests
  again.**
  - Was: In 0.4.18, every tenant commit synced inside the commit, one
    request at a time, as before 0.4.17's shared sync.
  - Effect: Each answered request is on disk as before; only the waiting
    behind other requests' syncs is gone.
  - Limit: Servers with objects in a bucket, or on PostgreSQL, were not
    affected.
  - Docs: [Durability](https://vcon-server.com/docs/durability/)

## [0.4.18] - 2026-11-26

### Added

- **Library: a `KeyWrap` trait for the backend that wraps tenant keys.**
  - Effect: `vcon_server::key_wrap` holds `KeyWrap` and `FileWrap`, the
    master key file backend the server uses; stored data is unchanged.
  - Limit: It has one backend, the master key file; the roadmap plans the
    others.

### Changed

- **Upgrading from 0.4.17: a PostgreSQL catalog needs `vcon-server
  migrate`; a data directory does not.**
  - Effect: The SQLite catalogs stay at schema version 10, and 0.4.17
    opens a data directory that 0.4.18 has served.
  - Do: With `catalog.backend = "postgres"`, stop every server, back up the
    database, and run `vcon-server migrate` with 0.4.18 before any server
    starts.
  - Limit: 0.4.17 refuses a database at schema version 15; the backup is
    the way back.
  - Docs: [From 0.4.17 to
    0.4.18](https://vcon-server.com/docs/upgrading/#from-0-4-17-to-0-4-18)
- **The roadmap gives each milestone a target month and lists what is not
  planned.**
  - Effect: The plan runs through December 2027, and each month is a target,
    not a promise.
  - Docs: [Roadmap](https://vcon-server.com/docs/roadmap/)
- **The roadmap and the 1.0 checklist plan six key wrapping backends.**
  - Effect: Azure Key Vault and Google Cloud KMS join HashiCorp Vault
    Transit, OpenBao, PKCS#11 and AWS KMS.
  - Docs: [1.0 checklist](https://vcon-server.com/docs/production-checklist/)
- **Several servers can serve one PostgreSQL catalog database.**
  - Effect: Servers share the database's lock and clock; one of them, under
    a lease, runs the purge sweep and the pack run for all.
  - Limit: A time written by release 0.4.17 or earlier keeps its server's
    clock and is judged by the database's.
  - Do: Stop every server of 0.4.17 or earlier and run `vcon-server
    migrate` before a server of this release starts.
  - Docs: [Several servers on one
    database](https://vcon-server.com/docs/postgres-catalog/#several-servers-on-one-database)
- **A PostgreSQL catalog moves to schema version 15.**
  - Effect: Tenant creates and new pack files are recorded under way; a
    new table holds the leases of the purge sweep and pack run.
  - Do: Run `vcon-server migrate` with the new binary before any server
    starts; a server refuses a database at version 14.
  - Docs: [Schema
    versions](https://vcon-server.com/docs/postgres-catalog/#schema-versions)

### Fixed

- **Readers on an older Parquet manifest no longer lose it early.**
  - Was: A start-up, a delete or a sweep removed every manifest but the
    newest, inside `storage.parquet.reader_grace`.
  - Effect: An older manifest stays for the reader grace unless a purge
    rewrites a pack file it names.
  - Docs: [Parquet storage](https://vcon-server.com/docs/parquet-storage/)
- **Stopping the server waits for a running sweep or pack run first.**
  - Effect: The run ends after the tenant it is on, then the server releases
    the data directory and logs `stopped`.
  - Do: Add `TimeoutStopSec=10min` to the systemd unit, so systemd waits
    for that step before it kills the server.
  - Limit: A stop can take as long as one tenant's purge or pack step.
  - Docs: [Stopping](https://vcon-server.com/docs/operations/#stopping)

## [0.4.17] - 2026-11-25

### Changed

- **Upgrading from 0.4.16: copy the data directory first; it is the only way
  back.**
  - Effect: The catalogs in the data directory move to schema version 10 the
    first time 0.4.17 opens them; no `vcon-server migrate` is needed.
  - Limit: 0.4.16 refuses a data directory that 0.4.17 has opened; a
    PostgreSQL catalog stays at version 14, so 0.4.16 still opens it.
  - Docs: [From 0.4.16 to
    0.4.17](https://vcon-server.com/docs/upgrading/#from-0-4-16-to-0-4-17)
- **A tenant's SQLite catalog serves concurrent writes and reads two to
  three times faster.**
  - Effect: Commits made at once share one disk sync; measured 3.0 to 3.2
    times the writes a second and 2.3 to 3.0 times the reads.
  - Limit: After a failed disk sync, that tenant's requests are answered
    `internal` until the server is restarted.
  - Docs: [Durability](https://vcon-server.com/docs/durability/)

### Fixed

- **A count in the audit log adds only to a counted record.**
  - Effect: The catalogs move to schema version 10 when the server first
    opens them.
  - Limit: An older release refuses a data directory this build has
    opened, so copy it before the upgrade.
  - Docs: [Counted
    records](https://vcon-server.com/docs/audit-logs/#counted-records)

## [0.4.16] - 2026-11-25

### Changed

- **The upgrade from 0.4.15 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.15 opens a
    data directory or a PostgreSQL database that 0.4.16 has served.
  - Docs: [From 0.4.15 to
    0.4.16](https://vcon-server.com/docs/upgrading/#from-0-4-15-to-0-4-16)

### Fixed

- **Quitting the terminal UI no longer waits for a request under way.**
  - Was: Quitting while the server had not yet answered a request could
    hold the exit for up to the request's 15 s timeout.
  - Effect: The UI ends every request under way and exits at once.
  - Docs: [Use it](https://vcon-server.com/docs/tui/#use-it)

## [0.4.15] - 2026-11-24

### Changed

- **Upgrading from 0.4.14: a data-directory deployment replaces the binary
  only.**
  - Effect: The catalogs stay at schema version 9; 0.4.14 opens a data
    directory that 0.4.15 has served.
  - Do: With `catalog.backend = "postgres"`, stop the server, back up the
    database, install 0.4.15 and run `vcon-server migrate` before it
    starts.
  - Limit: 0.4.14 refuses the database at schema version 14; the way back
    is the backup taken before `migrate`.
  - Docs: [From 0.4.14 to
    0.4.15](https://vcon-server.com/docs/upgrading/#from-0-4-14-to-0-4-15)
- **Reads that arrive together share one disk sync of their audit records.**
  - Effect: Each read is still answered only after its own record is on
    disk; the server runs 7.24% fewer instructions for 5,000 stores and
    10,000 reads.
  - Docs: [Scale numbers](https://vcon-server.com/docs/scale/)
- **On PostgreSQL, a read no longer waits for a write of its tenant to start.**
  - Effect: With 2 writers and 8 readers in one tenant, reads rose from 289
    to 502 a second; p99 fell from 55.4 to 33.1 ms.
  - Limit: Measured on a PostgreSQL 16 test server with fsync off; one
    fsync-on pair rose 132 to 220. SQLite shows no change.
  - Docs: [Reads while the tenant is
    written](https://vcon-server.com/docs/scale/#reads-while-the-tenant-is-written)
- **Stores and reads cost the server less CPU.**
  - Effect: With the SQLite catalog, the server runs 19.81% fewer
    instructions for 5,000 stores and 10,000 reads from 8 clients.
  - Limit: The PostgreSQL catalog is not changed.
- **A PostgreSQL catalog moves to schema version 14.**
  - Effect: Each store or replace records its write under way until its
    version's row is added, a step toward several servers on one database.
  - Do: Run `vcon-server migrate` with the new binary before any server
    starts; a server refuses a database at version 13.
  - Docs: [Schema
    versions](https://vcon-server.com/docs/postgres-catalog/#schema-versions)

### Fixed

- **A read that races its tenant's removal is no longer answered as damaged.**
  - Was: With several servers on one PostgreSQL database, a read during
    another server's removal of the tenant could fail with `A stored
    version is damaged`.
  - Effect: The removal first marks the tenant as being removed; from
    then on every server refuses the tenant's reads and writes as a
    removed tenant's.
  - Docs: [Schema
    versions](https://vcon-server.com/docs/postgres-catalog/#schema-versions)

## [0.4.14] - 2026-11-24

### Changed

- **The upgrade from 0.4.13 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.13 opens a
    data directory that 0.4.14 has served.
  - Docs: [From 0.4.13 to
    0.4.14](https://vcon-server.com/docs/upgrading/#from-0-4-13-to-0-4-14)

### Security

- **This release contains security fixes. Please update.**
  - Effect: url goes from 2.5.8 to 2.5.9, parquet from 60.1.0 to 60.2.0. The
    latest release contains the current security fixes.
  - Do: Install the latest release. Code that uses the library builds with
    parquet 60.2.0, which the crate now requires.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Fixed

- **A read during a pack run no longer reports an intact vCon as damaged.**
  - Was: Since 0.4.0, a read that met its version's first pack into a
    Parquet file failed with `A stored version is damaged`.
  - Effect: That read now reads the version again from its pack file,
    returns the whole body, and the audit log records it as answered.
  - Limit: Only servers with Parquet storage on were affected; the stored
    data was never changed.
  - Docs: [Parquet
    storage](https://vcon-server.com/docs/parquet-storage/#check-that-the-server-packs-its-objects)

## [0.4.13] - 2026-11-21

### Changed

- **The upgrade from 0.4.12 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.12 opens a
    data directory that 0.4.13 has served.
  - Docs: [From 0.4.12 to
    0.4.13](https://vcon-server.com/docs/upgrading/#from-0-4-12-to-0-4-13)

### Added

- **A page publishes measured ingest rates and read latencies.**
  - Effect: Each result names the machine, the commit and the vCon count;
    CI stores 100,000 vCons on each change and fails on any error.
  - Docs: [Scale numbers](https://vcon-server.com/docs/scale/)

### Fixed

- **Answers no longer wait 40 ms for the client's acknowledgement.**
  - Was: About one read in twenty took 40 ms more, since the server left
    Nagle's algorithm on its connections.
  - Effect: The server sets TCP_NODELAY on each connection; in the 10,000
    vCon pilot, read p95 went from 43.5 ms to 4.2 ms.
  - Docs: [Scale numbers](https://vcon-server.com/docs/scale/)

## [0.4.12] - 2026-11-20

### Changed

- **The upgrade from 0.4.11 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.11 opens a
    data directory that 0.4.12 has served.
  - Docs: [From 0.4.11 to
    0.4.12](https://vcon-server.com/docs/upgrading/#from-0-4-11-to-0-4-12)
- **The refusal of a secret file that another account owns has a new text.**
  - Effect: The error says "owned by another user", and names the server's
    uid and the `chown` to run.
  - Docs: [Secret
    files](https://vcon-server.com/docs/configuration/#secret-files)

## [0.4.11] - 2026-11-19

### Changed

- **The upgrade from 0.4.10 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.10 opens a
    data directory that 0.4.11 has served.
  - Docs: [From 0.4.10 to
    0.4.11](https://vcon-server.com/docs/upgrading/#from-0-4-10-to-0-4-11)

### Added

- **A page says what each release keeps compatible.**
  - Effect: It lists the changes that break a client, script,
    configuration, environment, stored data or log reader; CI compares
    each pull request with the last release.
  - Docs: [Stability](https://vcon-server.com/docs/stability/)

## [0.4.10] - 2026-11-18

### Changed

- **The upgrade from 0.4.9 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.9 opens a
    data directory that 0.4.10 has served.
  - Docs: [From 0.4.9 to
    0.4.10](https://vcon-server.com/docs/upgrading/#from-0-4-9-to-0-4-10)

### Fixed

- **A server whose log reader stops reading goes on answering requests.**
  - Effect: Log lines wait on a 1 MiB queue; a line that finds it full is
    dropped and counted.
  - Limit: The reader gets one `log lines dropped` line in place of the
    lines it lost.
  - Docs: [When the log's reader goes
    away](https://vcon-server.com/docs/operations/#when-the-log-s-reader-goes-away)

- **The Parquet storage page waits for each pack run to end.**
  - Was: Its check could list the files mid-run and miss the merged file.
  - Effect: The check waits for the run's `pack run` log line before it
    lists the files.
  - Docs: [Check that the server packs its
    objects](https://vcon-server.com/docs/parquet-storage/#check-that-the-server-packs-its-objects)

## [0.4.9] - 2026-11-17

### Changed

- **The upgrade from 0.4.8 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.8 opens a
    data directory that 0.4.9 has served.
  - Docs: [From 0.4.8 to
    0.4.9](https://vcon-server.com/docs/upgrading/#from-0-4-8-to-0-4-9)

### Added

- **Two pages: the 1.0 checklist and the on-disk formats.**
  - Effect: One lists what release 1.0 needs; the other lists each format's
    version and what each release since 0.4.0 wrote.
  - Docs: [The 1.0
    checklist](https://vcon-server.com/docs/production-checklist/), [On-disk
    formats](https://vcon-server.com/docs/on-disk-format/)

### Fixed

- **A server whose log pipe closed goes on answering requests.**
  - Effect: Log lines that cannot be written are dropped; requests are
    answered and a refused command exits 1.
  - Docs: [When the log's reader goes
    away](https://vcon-server.com/docs/operations/#when-the-log-s-reader-goes-away)

## [0.4.8] - 2026-11-16

### Changed

- **The upgrade from 0.4.7 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.7 opens a
    data directory that 0.4.8 has served.
  - Docs: [From 0.4.7 to
    0.4.8](https://vcon-server.com/docs/upgrading/#from-0-4-7-to-0-4-8)
- **The site and the READMEs say this project is not the vCon Conserver.**
  - Effect: A note under the home page's lead, in both READMEs and on the
    Producers page links to the Conserver at
    [github.com/vcon-dev/vcon-server](https://github.com/vcon-dev/vcon-server).
  - Docs: [Producers](https://vcon-server.com/docs/producers/)
- **The console opens a vCon by the server's masked view.**
  - Effect: The browser gets no name, number, subject or content until a
    Reveal, Play or Download; an open is recorded as `read_masked`.
  - Do: Count console opens as `read_masked`, or `legal_read_masked` in the
    Legal view, in any alert or report.
  - Docs: [Open a vCon
    masked](https://vcon-server.com/docs/console/#open-a-vcon-masked)
- **The audit log has a new action, `legal_read_masked`.**
  - Effect: Each masked view read through a legal route is recorded as
    `legal_read_masked` in the tenant's log.
  - Do: Add `legal_read_masked` to any alert, report or filter that lists
    actions.
  - Docs: [Audit log
    records](https://vcon-server.com/docs/audit-log-records/#every-action)
- **The library's `audit::Action` and `masked::Summary` have new members.**
  - Effect: Code that matches every `audit::Action` variant, or builds a
    `masked::Summary`, no longer compiles until it handles them.
  - Do: Add an arm for `Action::LegalReadMasked`, and set `recordings` in a
    `Summary`.

### Added

- **The legal reads take `?view=masked`.**
  - Effect: `GET /legal/vcons/{uuid}` and `/versions/{version}` answer the
    version's masked view, with `ETag` and `Vcon-State`.
  - Limit: It needs the `legal` scope; release 0.4.7 refuses it as
    `bad-query`.
  - Docs: [Masked view](https://vcon-server.com/docs/http-api/#masked-view)
- **The masked view lists the recordings the console plays.**
  - Effect: A `recordings` field names each such dialog and the audio type
    it plays as, with no content.
  - Docs: [Masked view](https://vcon-server.com/docs/http-api/#masked-view)

## [0.4.7] - 2026-11-16

### Changed

- **The upgrade from 0.4.6 is the binary alone.**
  - Effect: No stored data, configuration or schema changes; 0.4.6 opens a
    data directory that 0.4.7 has served.
  - Docs: [From 0.4.6 to
    0.4.7](https://vcon-server.com/docs/upgrading/#from-0-4-6-to-0-4-7)
- **The audit log has a new action, `read_masked`.**
  - Effect: Each masked view read is recorded as `read_masked` in the
    tenant's log; a reader that matches a fixed list of actions needs it.
  - Do: Add `read_masked` to any alert, report or filter that lists actions.
  - Docs: [Audit log
    records](https://vcon-server.com/docs/audit-log-records/#every-action)
- **The library's `audit::Action` has a new variant, `ReadMasked`.**
  - Effect: Code that matches every `audit::Action` variant no longer
    compiles until it handles `ReadMasked`.
  - Do: Add an arm for `Action::ReadMasked`.

### Added

- **A vCon's masked view: `GET /vcons/{uuid}?view=masked`.**
  - Effect: The server answers a vCon's form, counts and masked parties as
    JSON, with no name, subject, full number, address or content.
  - Limit: The legal routes refuse `view`; it needs the `read` scope.
  - Docs: [Masked view](https://vcon-server.com/docs/http-api/#masked-view)
- **The terminal UI shows a vCon's masked view and reveals one part on a key.**
  - Effect: Enter shows the masked view; a reveal key shows the parties,
    subject, dialog, analysis, links or the whole vCon.
  - Limit: Each reveal is recorded in the audit log; the server must offer
    the masked view.
  - Docs: [Reveal a part of a
    vCon](https://vcon-server.com/docs/tui/#reveal-a-part-of-a-vcon)

### Fixed

- **The `serving` line always comes before the first purge sweep's line.**
  - Was: The first sweep, pack run or rotation warning could be logged
    before `serving`.
  - Effect: A start logs `serving` first, then the background jobs' lines.
  - Docs: [Logs](https://vcon-server.com/docs/operations/#logs)

## [0.4.6] - 2026-11-14

### Changed

- **Upgrading from 0.4.5: a data-directory deployment replaces the binary
  only.**
  - Effect: The catalogs stay at schema version 9, and a downgrade is
    possible.
  - Do: With `catalog.backend = "postgres"` set on 0.4.5, run
    `vcon-server migrate` before the first start.
  - Limit: That database is then at schema version 13 and holds no tenants.
  - Docs: [From 0.4.5 to
    0.4.6](https://vcon-server.com/docs/upgrading/#from-0-4-5-to-0-4-6)
- **The release binaries are about 2 MB larger with the PostgreSQL catalog.**

  | Target | 0.4.5, as published | Built with the catalog |
  |---|---|---|
  | `x86_64-unknown-linux-gnu` | 50,457,584 bytes | 52,499,224 bytes |
  | `aarch64-unknown-linux-gnu` | 47,734,568 bytes | 49,603,432 bytes |
- **`cargo install` gets the PostgreSQL catalog with `--features postgres`.**
  - Effect: `cargo install vcon-server` and a build from source build the
    default features, as before, without the preview.
  - Do: Add `--features postgres` to either command to build it in.
  - Docs: [install with
    cargo](https://vcon-server.com/docs/install/#install-with-cargo)
- **The terminal UI page lists the keys once.**
  - Effect: One table names every key and the views it works in; the
    command is unchanged.
  - Docs: [Keys](https://vcon-server.com/docs/tui/#keys)

### Added

- **The catalogs can be kept in PostgreSQL, a preview the release binaries
  include.**
  - Effect: With `catalog.backend = "postgres"`, a server keeps its registry
    and every tenant's catalog in a PostgreSQL database.
  - Limit: One server serves a database, and a database starts with no
    tenant: no command moves a data directory's tenants.
  - Docs: [the limits of the
    preview](https://vcon-server.com/docs/postgres-catalog/#the-limits-of-the-preview)

### Fixed

- **`vcon-server migrate` frees the database before it returns.**
  - Was: A server started the moment `migrate` returned could be refused by
    the migration's locks.
  - Effect: `migrate` gives up both locks before it returns, also when it
    fails.
  - Limit: Only the PostgreSQL preview is affected.
  - Docs: [make the
    schema](https://vcon-server.com/docs/postgres-catalog/#make-the-schema)
- **The PostgreSQL preview's pages describe row-level security more exactly.**
  - Effect: They say what holds for every plan: with no tenant set, no row is
    returned or changed. The schema is unchanged.
  - Docs: [keep the catalogs in
    PostgreSQL](https://vcon-server.com/docs/postgres-catalog/)

## [0.4.5] - 2026-11-12

### Changed

- **Upgrading from 0.4.4 replaces the binary only, and a downgrade is
  possible.**
  - Effect: No stored data and no schema changes: the catalogs stay at
    schema version 9, the PostgreSQL preview's schema at version 6.
  - Do: Keep the 0.4.4 configuration: it is read as it was.
  - Limit: Three things look different after the upgrade; each is an entry
    of this section.
  - Docs: [From 0.4.4 to
    0.4.5](https://vcon-server.com/docs/upgrading/#from-0-4-4-to-0-4-5)
- **A new key's expiry is a whole second.**
  - Effect: `expires_at` of a key made by 0.4.5 has no fraction of a second,
    such as `2027-02-10T12:00:00Z`.
  - Do: Keep reading an `expires_at` with a fraction: keys made before keep
    the expiry they have.
  - Limit: A key lives up to one second less than the days asked, and never
    longer.
- **The terminal UI page shows every screen.**
  - Effect: The page has a table of the 25 screens the command draws and a
    section for each.
  - Docs: [terminal UI](https://vcon-server.com/docs/tui/)
- **A GitHub release's text is its changelog section.**
  - Effect: A release's text is the section of its version, then the line
    that says how to verify a download.

### Fixed

- **The terminal UI's last line names only the keys that act.**
  - Was: The connecting screen, an empty tenant and every failure showed
    the list's keys, which did nothing there.
  - Effect: On each screen of `vcon-server tui` the last line lists the keys
    that do something in the state shown.
  - Docs: [terminal UI](https://vcon-server.com/docs/tui/)
- **Two failure screens of the terminal UI say what can be done.**
  - Was: For an operator key, and for a key without the `read` scope, the
    screen said `Press r to try again, or q to quit.`.
  - Effect: The screen says `Press q to quit.`, since `r` cannot read
    another key.
  - Limit: While a message stands in place of the list, the keys that
    select and open do nothing.

## [0.4.4] - 2026-11-12

### Changed

- **No downgrade from 0.4.4: copy the data directory before the upgrade.**
  - Effect: 0.4.4's first open of a data directory brings the catalogs from
    schema version 4 to 9; a 0.4.3 configuration is read as it was.
  - Do: Copy the data directory, with the server stopped, before the
    upgrade.
  - Limit: Release 0.4.3 and earlier refuse a catalog at version 9: the copy
    is the only way back, and what is stored after it is lost.
  - Docs: [From 0.4.3 to
    0.4.4](https://vcon-server.com/docs/upgrading/#from-0-4-3-to-0-4-4)
- **The PostgreSQL catalog preview needs `vcon-server migrate` before a
  server starts.**
  - Effect: The database's schema goes from version 1 to 6, and only
    `vcon-server migrate` changes it.
  - Do: Run `vcon-server migrate` after the new binary is installed and
    before a server starts.
  - Docs: [Schema version 9, and no way back without the
    copy](https://vcon-server.com/docs/upgrading/#schema-version-9-and-no-way-back-without-the-copy)
- **A new key expires 90 days after it is made, unless its request says
  otherwise.**
  - Effect: This holds for `key create`, `POST /admin/tenants/{id}/keys`,
    `POST /tenant/keys` and the MCP tool `admin_key_create`.
  - Do: A script whose key is never replaced stops with 401 `key-expired`
    after 90 days: replace its key on a schedule, or use `--no-expiry`.
  - Limit: Keys made before the upgrade are not changed: they have no
    expiry and keep working.
  - Docs: [Keys made before the upgrade have no
    expiry](https://vcon-server.com/docs/upgrading/#keys-made-before-the-upgrade-have-no-expiry)
- **A request with both a key and the session cookie is refused.**
  - Effect: Every route answers 400 `key-and-session` to a request with an
    `Authorization` header and a cookie named `__Host-vcs_session`.
  - Limit: No release set that cookie, so a client is affected only if it
    sends a cookie of that name itself.
  - Docs: [From 0.4.3 to
    0.4.4](https://vcon-server.com/docs/upgrading/#from-0-4-3-to-0-4-4)
- **A reader of the audit log meets thirteen new actions and a new actor.**
  - Effect: The new actions are `user_add`, `user_list`, `user_deactivate`,
    `membership_grant`, `membership_revoke`, `role_cap_set`, `role_cap_read`,
    `settings_read`, `settings_set`, `membership_list`, `session_start`,
    `session_read` and `session_end`.
  - Do: Add them to a reader that knows a fixed list of actions, and read
    an `actor` of `user:` and a user id.
  - Limit: An `auth_failed` record may have the status 400 or 403.
  - Docs: [Audit log
    records](https://vcon-server.com/docs/audit-log-records/)
- **Code that uses the `vcon-server` library sets new members and matches
  new variants.**
  - Effect: `config::Config` gains `public_origin` and `keys_no_expiry`,
    `config::Operator` `public_origin`, `api::App` `origin`;
    `catalog::SCHEMA_VERSION` is 9.
  - Do: Set them in a struct literal, and take `audit::Actor::User` and the
    thirteen new `audit::Action` variants in a `match` that lists every
    variant.
- **`vcon-server tui` says a change to its files takes effect at the next
  start.**
  - Effect: When a request fails, the screen adds `A change to the client
    file or the key file takes effect at the next start.`
  - Limit: The command reads both files once, at start, so `r` never reads
    a corrected file.
  - Docs: [Terminal UI](https://vcon-server.com/docs/tui/)
- **The terminal UI page is rewritten, and shows sixteen screens.**
  - Effect: It has a quick start, a section and a screen for each task,
    reference tables, and each message with its cause and what to do.
  - Docs: [Terminal UI](https://vcon-server.com/docs/tui/)

### Security

- **This release contains security fixes. Please update.**
  - Effect: rusqlite goes from 0.41.1 to 0.42.0, SQLCipher from 4.19.0 to
    4.20.0, SQLite from 3.53.4 to 3.54.1; the file format does not change.
  - Do: Install the latest release. Code that uses the library builds with
    rusqlite 0.42.0 or later, which the crate now requires.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

### Added

- **Users and memberships, made and changed by five new commands on the
  host.**
  - Effect: `user add`, `user list`, `user deactivate`, `membership grant`
    and `membership revoke` run beside a running server.
  - Limit: Nobody can sign in as a user: no route reads them and no sign-in
    method exists yet; API keys work as before.
  - Docs: [Add users and
    memberships](https://vcon-server.com/docs/users-and-memberships/)
- **Roles give scopes, and a tenant's role cap limits the roles it grants.**
  - Effect: Each role gives one scope, `tenant-admin` the new scope
    `tenant_admin`, and `user list` prints each membership's `scopes`
    beside its `roles`.
  - Do: Set the cap with `tenant set-role-cap` and print it with
    `tenant role-cap`, on the host beside a running server.
  - Limit: A grant outside the cap is refused, and a role granted before
    the cap stops counting until the cap allows it again.
  - Docs: [Roles, scopes and a tenant's role
    cap](https://vcon-server.com/docs/roles-and-scopes/)
- **A tenant key with `tenant_admin` administers the tenant's settings and
  keys.**
  - Effect: It reaches `GET` and `PUT /tenant/settings`, `POST` and
    `GET /tenant/keys`, `DELETE /tenant/keys/{id}` and
    `GET /tenant/memberships`, in its own tenant.
  - Do: Give a key the scope with `key create --scope` or
    `POST /admin/tenants/{id}/keys`; the console's key form offers it.
  - Limit: An operator key is refused, and a key made at
    `POST /tenant/keys` stays within the role cap, never `tenant_admin` or
    `admin`.
  - Docs: [Administer a tenant with a
    key](https://vcon-server.com/docs/tenant-administration/)
- **Sessions and their CSRF protection, the fourth part of sign-in.**
  - Effect: `GET /session` and `POST /session/logout` take the cookie
    `__Host-vcs_session` and no key; nothing outside the tests starts a
    session yet.
  - Do: Set `public_origin`, and `operator.public_origin` for the operator
    listener, with different hosts; a listener without it serves no
    session.
  - Limit: The routes that take a key take no session yet.
  - Docs: [Set a listener's public origin for
    sessions](https://vcon-server.com/docs/session-origin/)
- **Keys show their expiry and last-used time; an operator can require an
  expiry.**
  - Effect: `key list`, `GET /admin/tenants/{id}/keys`, `GET /tenant/keys`,
    `admin_key_list` and the console's key table show `expires_at` and
    `last_used_at`.
  - Do: Choose 1 to 365 days with `key create --expires-days`,
    `expires_in_days` or the console's key form; set `keys.no_expiry` to
    `false` to refuse keys with no expiry.
  - Limit: The last-used time is the start of the minute, written at most
    once a minute; a failure to write it refuses no request.
  - Docs: [Set a key's expiry and see when it was last
    used](https://vcon-server.com/docs/tenant-administration/#set-a-key-s-expiry-and-see-when-it-was-last-used)

### Fixed

- **The terminal UI page quotes the 503 message the UI shows.**
  - Was: The page said a refused list shows `the server answered 503
    (unavailable)`.
  - Effect: It quotes the problem's title, as the UI shows it:
    `the server answered 503 (The service cannot answer now)`.
  - Docs: [Terminal UI](https://vcon-server.com/docs/tui/)
- **`vcon-server tui` keeps `? help` and `q quit` on a narrow terminal's
  last line.**
  - Was: In a terminal narrower than its last line (59 columns in the list,
    49 in the detail view), the key hints were cut.
  - Effect: The last line always ends with `? help` and `q quit`, and leaves
    out, whole, the hints that do not fit.
- **`vcon-server tui` wraps the line above the key hints.**
  - Was: A failed next page showed `The next page was not read: the server
    did not answer: error sending request for`, cut, with no cause.
  - Effect: The line wraps, up to half of the screen, where it was one line
    cut at the terminal's edge.
- **`vcon-server tui` says `not connected` after its key is revoked.**
  - Was: A key revoked while the command ran left the first line saying
    `connected`, with the tenant, above `the server refused the key (401)`.
  - Effect: The first line says `not connected`, as at start, and `r` asks
    for the key again.

## [0.4.3] - 2026-11-11

### Changed

- **An upgrade from 0.4.2 is the binary alone.**
  - Effect: The catalogs keep their schema version, and 0.4.2 opens a data
    directory that 0.4.3 has served.
  - Do: Keep the 0.4.2 configuration: it is read as it was.
  - Limit: Five changes can break something around a 0.4.2 deployment, and
    one breaks code that uses the library; each is an entry of this section.
  - Docs: [From 0.4.2 to
    0.4.3](https://vcon-server.com/docs/upgrading/#from-0-4-2-to-0-4-3)
- **A reader of the audit log meets seventeen new actions.**
  - Effect: The fourteen reveal actions, `reveal_<part>` and
    `legal_reveal_<part>`, and `wrong_listener`, `listener_full` and
    `csp_report` are new.
  - Do: Before installing the binary, add them to any rule, parser or report
    that lists actions.
  - Limit: A `listener_full` record has `null` as its `status`, and a server
    without an `[operator]` table never writes `wrong_listener`.
  - Docs: [Audit log
    records](https://vcon-server.com/docs/audit-log-records/)
- **The console's Reveals are recorded as reveals, where 0.4.2 wrote reads.**
  - Effect: The tenant log holds `reveal_<part>` where 0.4.2 wrote `read`,
    and `legal_reveal_<part>` where it wrote `legal_read`.
  - Do: To count every read of content, count the `reveal_` actions with
    `read`, and the `legal_reveal_` actions with `legal_read`.
  - Limit: Opening a vCon and **Download** are still `read`.
  - Docs: [Reveals](https://vcon-server.com/docs/audit-logs/#reveals)
- **The console has three new paths, and its policies a reporting
  directive.**
  - Effect: `/console/player.html`, `/console/player.js` and
    `POST /console/csp-report` are new; both policies end with
    `report-uri /console/csp-report`.
  - Do: In a proxy that passes the console's paths by name, pass all three,
    and pass each `Content-Security-Policy` header unchanged.
  - Limit: A check that holds either policy byte for byte needs the new
    value; a proxy that passes all of `/console/` needs no change.
  - Docs: [From 0.4.2 to
    0.4.3](https://vcon-server.com/docs/upgrading/#from-0-4-2-to-0-4-3)
- **`/openapi.json` lists the answers of a server with an operator
  listener.**
  - Effect: It names the problem type `wrong-listener` and lists 403 for
    `GET /health`, `GET /key` and `GET /openapi.json`.
  - Limit: Those three routes answer 403 only on a server with an operator
    listener.
  - Docs: [Operator listener](https://vcon-server.com/docs/operator-listener/)
- **Code that builds `config::Config` or `api::App` sets their new
  members.**
  - Effect: `config::Config` has `operator`, `connection` and `reports`;
    `api::App` has `plane` and `reports`, an `api::ReportGate` made from
    `api::ReportLimits`.
  - Do: Set them in a struct literal; `None` for `operator` and
    `access::Plane::Both` for `plane` keep the behavior as it was.
- **Code that matches `audit::Action` or names the type of
  `console::FILES` changes.**
  - Effect: `audit::Action` has five new variants, `Reveal`, `LegalReveal`,
    `WrongListener`, `ListenerFull` and `CspReport`; `console::FILES` is
    `[File; 6]`, where it was `[File; 4]`.
  - Do: Take the five variants in a `match` that lists every variant.
  - Limit: `api::serve` takes any `api::Accept` (`accept`, and `local` with
    a default), which `tokio::net::TcpListener` implements; no public item
    is removed.
- **The documentation's sidebar folds behind one button on a narrow
  screen.**
  - Effect: A page's own content comes first; without JavaScript the
    sidebar is shown as before.
- **Three documentation pages each keep to one kind of writing.**
  - Effect: The audit log's record members and actions, and the steps for
    reading a log, are on two new pages.
  - Limit: Every heading the three pages had is still there, so a link to
    one still lands on it.
  - Docs: [Audit log records](https://vcon-server.com/docs/audit-log-records/),
    [Read the audit logs](https://vcon-server.com/docs/read-audit-logs/),
    [Connect an AI agent over MCP](https://vcon-server.com/docs/connect-mcp/)
- **The `parquet` crate goes from 60.0.0 to 60.1.0.**
  - Effect: It writes `export parquet` files and Parquet storage's pack
    files; the export round trip, DuckDB reads and Parquet storage on S3
    pass unchanged.
- **A build from source fetches from crates.io alone.**
  - Effect: rusqlite goes from 0.41.0 to 0.41.1, and the fork of rusqlite
    from github.com is gone.
  - Do: With a mirror of crates.io or `cargo vendor`, a build from source,
    tests included, needs no other host.
  - Limit: The catalogs are opened with the same settings as before.

### Added

- **An operator listener serves operator keys on an address of their own.**
  - Effect: With an `[operator]` table, `serve` also listens on
    `operator.listen`, for operator keys only, and `listen` serves tenant
    keys only.
  - Limit: A valid key at the other listener is refused with 403
    `wrong-listener`, on every route and on `/mcp`; without the table
    nothing changes.
  - Docs: [Operator listener](https://vcon-server.com/docs/operator-listener/)
- **The console plays a recording that a vCon holds inside a dialog.**
  - Effect: Each dialog whose `body` is `base64url` or `base64` and whose
    `mediatype` is `audio/wav`, `audio/mpeg`, `audio/ogg` or `audio/opus`
    has a **Play** button.
  - Limit: A recording is played up to 104,857,600 bytes; one at a link is
    never loaded, and `application/ogg` is not played.
  - Docs: [Play a
    recording](https://vcon-server.com/docs/console/#play-a-recording)
- **A how-to gets a Let's Encrypt certificate in place of the self-signed
  one.**
  - Effect: certbot gets it by HTTP-01 or DNS-01, and a deploy hook installs
    each new certificate and restarts the server; clients need no CA file.
  - Docs: [Get a Let's Encrypt
    certificate](https://vcon-server.com/docs/lets-encrypt/)
- **The terminal UI's page and the home page show its list and detail
  screens.**
  - Effect: The screens are drawn by the UI's own code.
  - Docs: [Terminal UI](https://vcon-server.com/docs/tui/)
- **A read of a vCon can be recorded as a reveal of one part.**
  - Effect: `GET /vcons/{uuid}?reveal=<part>`, also on
    `GET /legal/vcons/{uuid}` and
    `GET /legal/vcons/{uuid}/versions/{version}`, records `reveal_<part>` or
    `legal_reveal_<part>`.
  - Do: Name the part: `parties`, `subject`, `dialog`, `analysis`, `links`,
    `all` or `audio`.
  - Limit: The answer and scope are those of the read without it; a
    `reveal` given twice, beside another parameter or with no part is
    `bad-query` (400).
  - Docs: [Reveals](https://vcon-server.com/docs/audit-logs/#reveals)
- **A browser reports a broken console policy to `POST /console/csp-report`.**
  - Effect: The route takes no key, stores and logs nothing of a report, and
    answers 204; each request is counted as `csp_report`.
  - Do: Bound a listener's reports a minute with `limits.csp_reports`
    (default 120) and, from one source address,
    `limits.csp_reports_per_address` (default 20).
  - Limit: A request past either is answered 429 with a `Retry-After`
    header and no write of its own.
  - Docs: [Reports of a broken
    policy](https://vcon-server.com/docs/console/#reports-of-a-broken-policy)
- **The `vcon-server` library has new items for connection limits, reports
  and the terminal.**
  - Effect: `api::ConnectionLimits` (`max`, `handshake`, `first_head`,
    `head`, `idle`, `goodbye`, `accept_pause`), `api::serve_within`,
    `api::serve_observed`, `console::REPORT_PATH`, `audit::count_many` and
    `tui::with_terminal` are new.
  - Do: Call `api::serve_within` for `api::serve` with limits, and
    `api::serve_observed` to have a function called each time a listener
    fills.
  - Limit: `console::router()` answers a report at `REPORT_PATH` with 204
    and counts nothing.

### Fixed

- **The library page's example passes `application/vcon` to
  `vcon::read::inspect`.**
  - Was: The `vcon` crate's README and the library page passed
    `application/vcon+json`, which the server refuses with
    `unsupported-media-type`.
  - Effect: The example passes `application/vcon`; the vCon draft registers
    `application/vcon` and `application/vcon+gzip`.
  - Docs: [The vcon library](https://vcon-server.com/docs/library/)
- **The site's pages no longer fetch the search index before a search.**
  - Was: Each page fetched the search index, a file of over a megabyte,
    before the search box was used.
  - Effect: A page fetches the index once its search box is used.
- **The documentation lists its pages under five group headings.**
  - Was: Five pairs of pages shared a place in the order.
  - Effect: The sidebar and index start with install, getting started and
    the first vCon, and no two pages share a place.
- **Each how-to guide says what to do when a step fails.**
  - Effect: `llms.txt` links every page once, and between releases the
    status page lists what the newest release does not hold yet.
- **The site uses US spelling, and lists `GET /key` among any key's
  routes.**
  - Was: Seven words were not in US spelling, and the tenants-and-keys page
    left `GET /key` out of the routes any valid key may ask.
  - Effect: The seven words are in US spelling, and the page lists
    `GET /key`.
- **The PostgreSQL preview's stop message says which tables to remove.**
  - Was: It said to set `catalog.backend = "local"`, and a configuration
    with that and the `[catalog.postgres]` table is refused.
  - Effect: It says to remove the `[catalog]` and `[catalog.postgres]`
    tables.
  - Limit: Only a build with the `postgres` feature prints it.
- **The upgrade and operations pages put root's copies in
  `/backup/stopped`.**
  - Was: They made `/backup` a directory for root alone
    (`install -d -m 0700 /backup`), so
    `vcon-server backup /backup/vcon-server/...` run as `vcon` was refused.
  - Effect: The copies root makes go in `/backup/stopped`.
  - Docs: [Back up and
    restore](https://vcon-server.com/docs/backup-and-restore/)
- **Three pages are corrected: `check`'s members, a held tenant's removal,
  the source layout.**
  - Was: The tenants-and-keys page said a tenant under a legal hold is
    refused with `under-hold` whatever the query.
  - Effect: It says that without `force=true` the answer is `holds-vcons`;
    the operations and development pages have the four members and seven
    files they left out.
- **The site's search box edge and focus rings are fixed.**
  - Was: The search box's edge had a contrast of 1.2 to 1 against the page;
    WCAG 1.4.11 asks 3 to 1.
  - Effect: The focus ring of the sidebar's links and of the home page's
    code blocks is no longer cut off by the box around them.
- **A listener holds at most `limits.connections` connections at once.**
  - Effect: At 512, or the number set from 1 to 65536, a new connection
    waits in the system's queue until one ends.
  - Do: Keep the number below the process's limit on open files.
  - Limit: 0.4.2 refuses a configuration that has one of this release's five
    new `limits` keys.
  - Docs: [Connection
    limits](https://vcon-server.com/docs/configuration/#connection-limits)
- **A connection that waits for its next request is closed after
  `limits.timeouts.idle` seconds.**
  - Effect: The limit is 120 seconds unless set from 1 to 3600, for HTTP/2
    with no stream open and HTTP/1.1 between requests.
  - Do: Set `idle = 30` in `[limits.timeouts]` to close an idle connection
    after 30 seconds.
  - Limit: A client finds the connection closed and opens another.
  - Docs: [Connection
    limits](https://vcon-server.com/docs/configuration/#connection-limits)
- **A connection whose TLS handshake or request head stalls is closed.**
  - Effect: The limits are 10 seconds for the handshake, 30 for the first
    request head and 30 for an HTTP/1.1 request head.
  - Do: Change them with `limits.timeouts.handshake`,
    `limits.timeouts.first_head` and `limits.timeouts.head`, each from 1 to
    3600 seconds.
  - Docs: [Connection
    limits](https://vcon-server.com/docs/configuration/#connection-limits)
- **A listener goes on after a connection that the system cannot hand it.**
  - Effect: It takes the next one at once after a connection's own failure
    and after one second otherwise, with a warning in the log.
- **A stop signal right after the `serving` line stops the server in
  order.**
  - Was: The server took SIGTERM and SIGINT only after that line, so a
    supervisor that stopped it at once could find it killed by the signal.
  - Effect: It stops with exit status 0: `serve` takes both signals before
    it opens the data directory.
  - Limit: A server that cannot take them does not start:
    `the stop signals cannot be taken`.

### Security

- **This release contains security fixes. Please update.**
  - Effect: rustix goes from 1.1.5 to 1.1.6. The latest release contains the
    current security fixes.
  - Do: Install the latest release.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

## [0.4.2] - 2026-11-10

### Changed

- **An upgrade from 0.4.1 is the binary alone.**
  - Effect: Nothing in this release breaks a 0.4.1 deployment; the catalogs
    keep their schema version, and 0.4.1 opens a data directory 0.4.2 has
    served.
  - Docs: [From 0.4.1 to
    0.4.2](https://vcon-server.com/docs/upgrading/#from-0-4-1-to-0-4-2)
- **The console opens a vCon masked, and each reveal reads it again.**
  - Effect: A summary shows its form, counts and each party as a number's
    last four digits or an address's domain; a reveal shows the text.
  - Do: In a proxy that passes the console's paths by name, also pass its
    fourth file, `/console/format.js`.
  - Limit: The HTTP API is as it was: `GET /vcons/{uuid}` and the legal
    reads answer as in 0.4.1.
  - Docs: [Console](https://vcon-server.com/docs/console/)
- **The `vcon-server` crate's default features now include `tui`.**
  - Effect: A build with default features compiles ratatui 0.30.2 and,
    through it, crossterm 0.29.0.
  - Do: Depend on the crate with `default-features = false` to build it as
    before, without them.
  - Limit: The library's public items are all still there; `tui`,
    `commands::migrate`, `console::FILES`, `console::File` and
    `console::path_of` are new.
- **The PostgreSQL catalog preview needs `vcon-server migrate` before it
  connects.**
  - Effect: With `catalog.backend = "postgres"`, a connection refuses a
    database without the schema, where 0.4.1 connected and stopped.
  - Limit: `migrate` refuses a configuration whose `catalog.backend` is
    `"local"`, and neither release serves from PostgreSQL.
  - Docs: [Make the
    schema](https://vcon-server.com/docs/postgres-catalog/#make-the-schema)

### Added

- **`vcon-server tui` lists the vCons of one key's tenant in a terminal.**
  - Effect: It shows each one's uuid, version and times, as a client of a
    running server's HTTP API with a `read` key from a client file.
  - Do: Use the release binaries, `cargo install` or a build from source:
    the new cargo feature `tui` is on by default.
  - Limit: It reads only, and never a vCon's content; a build made with
    `--no-default-features` says it has no terminal UI.
  - Docs: [Terminal UI](https://vcon-server.com/docs/tui/)
- **`vcon-server migrate` makes the PostgreSQL catalog preview's schema.**
  - Effect: It makes the schema as `vcon_owner`, one transaction per schema
    version, alone: it takes the locks every server and command shares.
  - Limit: A connection refuses any schema version but the binary's; a
    server refuses a role that owns the catalog or can act as its owner.
  - Docs: [Make the
    schema](https://vcon-server.com/docs/postgres-catalog/#make-the-schema)
- **The library has a column codec for the PostgreSQL catalog.**
  - Effect: `envelope::column` seals a column under a per-row key derived
    from the catalog key, with AES-256-GCM, and finds values by
    HMAC-SHA256.

### Fixed

- **`vcon-server tui` keeps the connection whole in a narrow terminal.**
  - Was: In a terminal narrower than its first line, the server's address
    was the first part shortened.
  - Effect: The address loses `https://`, then the tenant's id is
    shortened, then the tenant is left out, and only then is the address
    shortened.
- **`vcon-server tui` without a terminal says `a terminal is required`.**
  - Was: It said `the terminal: No such device or address (os error 6)`.
  - Effect: It exits with code 1, says which of standard input and standard
    output is not a terminal, and checks before it reads the key file.
- **`vcon-server tui` says what is wrong with a server certificate it
  refuses.**
  - Was: It showed the TLS library's text.
  - Effect: It names a certificate authority's certificate (`CA:TRUE`), an
    untrusted signer, another name, an expired certificate or one not valid
    yet, and what to do.
  - Limit: Each is still refused before any request is sent.
  - Docs: [Terminal UI](https://vcon-server.com/docs/tui/)
- **The library's documentation has no link to a private item.**
  - Was: Two links from public documentation in `mcp/fence.rs` led to a
    private item.
  - Effect: The documentation builds with rustdoc's warnings denied.

## [0.4.1] - 2026-11-09

### Changed

- **Breaking: every secret file is held to one rule, and `serve` stops on
  a refusal.**
  - Effect: `master_key`, `tls.key`, the S3 and PostgreSQL secret files,
    the `rekey master --new-master` file and the MCP `key_file` are all
    checked.
  - Do: Before installing, run `stat -c '%a %U %n'` on each secret file,
    and `chmod 600` (or `chown` to the server's account) any that fails.
  - Limit: A file passes as a regular file owned by the process's user or
    root, with no bit of `0027`: `0600`, `0400` and `0640`.
  - Docs: [From 0.4.0 to 0.4.1: the secret-file
    rule](https://vcon-server.com/docs/upgrading/#from-0-4-0-to-0-4-1-the-secret-file-rule)
- **Code that matches the library's `KeyError` or `TlsError` takes a new
  arm.**
  - Effect: `KeyError` gains `Refused(String)` and `TlsError` gains
    `KeyFile(String)`; neither enum is `#[non_exhaustive]`.
  - Limit: A directory given as the master key is now `KeyError::Refused`,
    not `KeyError::Read`.

### Added

- **A PostgreSQL catalog preview, behind the `postgres` cargo feature, not
  on by default.**
  - Effect: `backend = "postgres"` in `[catalog]`, with a
    `[catalog.postgres]` table and `storage.objects = "s3"`, checks every
    key and the database at start.
  - Do: Build with `--features postgres`, which also turns on `s3`.
  - Limit: Then `serve` and every command stop with exit code 1: the
    catalogs are not kept in PostgreSQL yet.
  - Docs: [Keep the catalogs in
    PostgreSQL](https://vcon-server.com/docs/postgres-catalog/)

### Fixed

- **The S3 how-to waits until RustFS or MinIO answers `403`.**
  - Was: It waited for any answer, then expected `403`; a service still
    starting answers `503`, which ended the wait and failed the next step.
  - Effect: Each wait now ends on the `403`.
  - Docs: [Keep vCons in an S3
    bucket](https://vcon-server.com/docs/s3-storage/)

### Security

- **This release contains security fixes. Please update.**
  - Effect: rmcp goes from 3.8.0 to 3.9.0. The latest release contains the
    current security fixes.
  - Do: Install the latest release. Code that uses the library builds with
    rmcp 3.9.0 or later, which the crate now requires.
  - Docs: [Latest
    release](https://github.com/NormB/vcon-server/releases/latest)

## [0.4.0] - 2026-11-06

### Changed

- **Every catalog moves to schema version 4, which release 0.3.0 does not
  open.**
  - Effect: A server brings an older catalog up to date; the new places for
    metadata levels and Parquet pack files stay empty until versions are
    packed.
  - Do: Copy the data directory before the upgrade: 0.3.0 opens neither
    version 3 nor 4, so the copy is the way back.
  - Docs: [From 0.3.0 to
    0.4.0](https://vcon-server.com/docs/upgrading/#from-0-3-0-to-0-4-0)
- **`serve` refuses to start without `[storage.parquet]` once a version is
  packed.**
  - Effect: The refusal names the table to put back.
  - Limit: `vcon-server check` gives each tenant's `packed` versions and
    reports them without the table as a problem; other commands run as
    before.
  - Docs: [Keep vCons as Parquet files in a
    bucket](https://vcon-server.com/docs/parquet-storage/)

### Added

- **Sealed vCon objects can be kept in a bucket of an S3-compatible
  service.**
  - Effect: With `storage.objects = "s3"` and `[storage.s3]`, RustFS, MinIO
    or AWS S3 holds each object; the catalogs and the master key stay in
    `data_dir`.
  - Do: Set `allow_versioning` for a bucket with versioning on, which is
    refused without it.
  - Limit: The first data directory to start on an empty bucket and prefix
    claims it (`<prefix>vcon-server.claim`), and any other is refused there.
  - Docs: [Keep vCons in an S3
    bucket](https://vcon-server.com/docs/s3-storage/)
- **`vcon-server storage move-objects` moves the sealed objects from the
  data directory to the bucket.**
  - Effect: Each object is written, read back and compared byte for byte
    before its file is removed, so a run that stops loses nothing.
  - Do: Run it while no server runs; a server that kept its objects
    locally then moves to Parquet storage with `[storage.parquet]`.
  - Limit: It prints, per tenant, how many moved and how many versions
    `check` then finds without an object.
  - Docs: [Move objects stored in the data
    directory](https://vcon-server.com/docs/s3-storage/#move-objects-stored-in-the-data-directory)
- **Parquet storage packs each tenant's objects in the bucket into Parquet
  files.**
  - Effect: With `[storage.parquet]`, a pack run at start and every
    `pack_interval` seconds (300 unless set) packs one store date at a time.
  - Do: Use `export parquet` for queryable columns: the files hold a
    version's id, store time and sealed bytes only.
  - Limit: An object over `pack_limit` (16 MiB unless set) stays an object;
    a bucket with versioning or Object Lock is refused at start.
  - Docs: [Keep vCons as Parquet files in a
    bucket](https://vcon-server.com/docs/parquet-storage/)
- **`vcon-server export parquet` copies a tenant's kept versions as Parquet
  files.**
  - Effect: `vcon-server export parquet --tenant <id> --to <dir |
    s3://bucket/prefix> [--since <time>] [--until <time>]` writes the files,
    then a manifest.
  - Do: Reach a bucket with the new `[export.s3]` table, or with
    `[storage.s3]`'s service and keys.
  - Limit: It runs beside a serving server and changes nothing in the store
    but one `export` record in the tenant's audit log.
  - Docs: [Export to
    Parquet](https://vcon-server.com/docs/export-parquet/)
- **Each tenant has a metadata level for its Parquet exports.**
  - Effect: `none`, the default, holds the version id, store time and sealed
    body; `counts` adds sizes, times and counts; `full` the uuid, subject
    and parties.
  - Do: Set it with `vcon-server tenant set-metadata` or
    `PUT /admin/tenants/{id}/metadata`; the tenant list shows it as
    `metadata`.
  - Limit: Statistics are written only for the time and count columns, and
    no column has a dictionary page.
  - Docs: [Export to
    Parquet](https://vcon-server.com/docs/export-parquet/)
- **The `vcon` crate reads the members an export copies, in
  `vcon::read::fields`.**
  - Effect: `created_at`, `updated_at`, `subject`, each party's `tel`,
    `mailto` and `name`, and the number of dialogs, also inside a signed
    vCon.
- **Start-up recovery logs how many objects it removed.**
  - Effect: `start-up recovery removed objects that no catalog row names
    removed=<n>`, for local files and for objects in a bucket.
  - Was: It removed them without a word.
- **The documentation covers MinIO and AWS S3, and more client examples.**
  - Effect: The S3 how-to has their setup, checks and troubleshooting, the
    services' required support for conditional writes, and every start-up
    refusal.
  - Do: Read the client examples for gzip, `If-Match`, paging, a legal
    hold, an audit read, an admin call and MCP.
  - Docs: The audit-logs page lists every action, the command line page has
    `serve`, and the library page shows `vcon::write`.

### Fixed

- **A purge sweep goes on when a version's object file is already gone.**
  - Was: It stopped with an I/O error after deleting the row, so the rest of
    the sweep and the WAL checkpoint after it did not run.
  - Effect: A missing object now counts as removed.
- **A read the storage fails to give answers `500 internal`, not
  `500 damaged`.**
  - Was: An unreadable object file, a key page not locked or an S3 service
    not reached answered `500 damaged`, and `check` listed the version as
    damaged.
  - Effect: The server logs `a stored version's object could not be read`
    with the failure's `kind`, never its text, a key or an id.
  - Limit: `damaged` is now only a missing object whose row is kept, or one
    that does not decrypt and authenticate.
- **`vcon-server check` says a tenant's objects cannot be read, not its
  catalog.**
  - Was: It reported `its catalog cannot be opened: Io`, though the catalog
    had opened.
  - Effect: It reports `its objects cannot be read:` with the failure's kind
    and error number, such as `permission denied (os error 13)`.
  - Limit: Any other failure of the examination is `it could not be
    examined:` with its error.
- **The crate and OpenAPI descriptions and the site use US spelling.**
  - Was: They spelled "authorised", "behaviour", "licence" and
    "honour(ed)".
  - Effect: Each is in US spelling, and the development page's "Licence"
    heading is now "License".

## [0.3.0] - 2026-11-04

### Added

- **An MCP server lets AI agents use the API with one key.**
  - Effect: `POST /mcp` on the TLS listener, and `vcon-server mcp --config
    <client file>` on stdin and stdout, offer 19 tools, each counted as
    action `mcp`.
  - Limit: Each call passes the key's rate, a free slot, a known tool, its
    scope and fitting arguments; a result holds at most `mcp.response_bytes`.
  - Docs: [MCP](https://vcon-server.com/docs/mcp/)
- **`vcon::write` builds vCons of the core draft, unsigned and gzipped.**
  - Effect: The output is compact JSON with members in the draft's order,
    and `read::inspect` reads it back with the same form, gzip flag and uuid.
  - Do: Use `Vcon::amend` and `Vcon::redact` to copy a vCon under a new uuid
    that links the prior one, and `uuid_v8` for the draft's uuid.
  - Limit: It refuses what core-04 does not allow and names the JSON path;
    `WriteError` implements `std::error::Error`.
  - Docs: [The vcon library](https://vcon-server.com/docs/library/)
- **`vcon::write` signs and encrypts vCons with `sign`, `sign_again` and
  `encrypt`.**
  - Effect: `sign` writes a General JWS JSON Serialization, `sign_again` up
    to `read::MAX_SIGNED_LAYERS` layers, and `encrypt` a General JWE of a
    signed vCon.
  - Do: Bring the cryptography through the `Signer`, `ContentEncrypter` and
    `KeyEncrypter` traits; a payload can be gzipped first (`Compression`).
  - Limit: The input is read under the caller's `read::Limits`, and every
    output reads back with `read::inspect`.
- **Each release holds a cosign signature and its build provenance.**
  - Effect: `SHA256SUMS.txt.sigstore.json` is a keyless signature over
    `SHA256SUMS.txt`, and `vcon-server-<version>.intoto.jsonl` the build
    provenance.
  - Limit: 0.2.0 and earlier have neither file.
  - Docs: [Check the signed
    checksums](https://vcon-server.com/docs/install/#check-the-signed-checksums)

### Changed

- **The release binaries run on Debian 12, Ubuntu 22.04 and AlmaLinux 9.**
  - Was: The 0.2.0 binaries needed glibc 2.38 and did not start there.
  - Effect: They are built on glibc 2.34 (AlmaLinux 9), run on all three
    before a release, and built reproducibly.
- **A failure to open `server.sqlite` at start says which step failed.**
  - Was: It said only `Io`.
  - Effect: It names the step, the file and the error underneath: a wrong
    key, an unfinished recovery, or the system's error.

### Fixed

- **The files the server writes are mode `0600` and its directories `0700`,
  whatever the umask.**
  - Effect: Every file in the data directory or a backup is `0600`, and
    every directory `0700`.
- **A new object file stays when a commit may have been kept.**
  - Effect: The file stays when SQLite cannot say whether a failed COMMIT
    was kept, and start-up recovery removes it only if no row names it.

## [0.2.0] - 2026-10-27

### Added

- **The `not-a-vcon` problem (422).**
  - Effect: It answers a refusal from the vcon library that this server
    does not name with a problem of its own.
- **`vcon-server backup <dir>` copies the data directory while the server
  runs.**
  - Effect: Each catalog is copied with SQLite's online backup API, then its
    object files; the copy opens under the same master key.
  - Limit: A purge or tenant removal during the copy makes it try again, at
    most 5 times; the admin log records each run as `backup`.
  - Docs: [Back up and
    restore](https://vcon-server.com/docs/backup-and-restore/)
- **The `vcon` and `vcon-server` crates are published on crates.io with each
  release.**
  - Effect: After the GitHub release, each crate whose version crates.io
    does not have yet is published.
  - Limit: 0.1.0 was published by hand.

### Changed

- **vcon 0.2.0 moves the reading API into `vcon::read`.**
  - Effect: `inspect`, `Inspection`, `Limits`, `Rejection`,
    `MAX_SIGNED_LAYERS` and `MAX_JSON_DEPTH` are there; `Form` and
    `parse_uuid` stay at the crate root.
  - Do: Make limits with `Limits::new`: `Inspection`, `Limits` and
    `Rejection` are `#[non_exhaustive]`.
  - Limit: `CRATE_NAME` is gone.

## [0.1.0] - 2026-10-26

### Added

- **The first release: the `vcon` library and the `vcon-server` binary.**
  - Effect: One Cargo workspace holds both, with `vcon-server --version`, a
    README and this changelog.
  - Limit: The license is MIT OR Apache-2.0; `LICENSES/` holds both texts
    by SPDX identifier (`Apache-2.0.txt`, `MIT.txt`).
- **`vcon::inspect` reads a received vCon without changing it.**
  - Effect: It reports its form (unsigned, signed or encrypted), whether it
    is gzipped, and its uuid, or why it cannot be stored.
- **`GET /vcons` lists a tenant's live vCons, newest first, a page at a
  time.**
  - Effect: The order is by when each was first stored, with a cursor, and
    `since` and `until` bound the list.
  - Limit: A tenant catalog made by an earlier build gains the first-store
    time when it is next opened.
- **`GET /audit` and `GET /admin/audit` read the audit logs a page at a
  time.**
  - Effect: A tenant key with the new `audit` scope reads its tenant's log,
    an operator key the admin log, as the lines `audit export` writes.
  - Limit: Each read is recorded as `audit_read`.
- **`GET /key` answers the calling key's own id, tenant and scopes.**
  - Effect: Each call is recorded as `key_info`.
- **An OpenAPI 3.1 description of the HTTP API.**
  - Effect: It is served at `GET /openapi.json` to any valid key and
    published at <https://vcon-server.com/openapi.json>.
- **The console, a web page at `/console/`, signs in with an API key.**
  - Effect: The key is held in page memory only, and the page is served with
    a strict content-security policy and no framing.
  - Do: List, read as text (gzip inflated), store from a file and delete
    vCons; with a legal key, see versions, hold, release and restore.
  - Limit: Each view shows only to a key whose scopes allow it, and each
    action leaves the same audit record as the API.
- **The console shows the audit logs, and tenants and keys to an operator
  key.**
  - Effect: The audit log view shows the tenant log or the admin log, a page
    at a time.
- **Both crates are ready for crates.io.**
  - Effect: Each has its crates.io README, page metadata and the two license
    texts, and packages only its sources.
- **Client examples in `clients/` for curl, Python, TypeScript, Go and
  Rust.**
  - Effect: Each stores, lists, reads and deletes a vCon.

### Changed

- **A build of the repository fetches a fork of rusqlite from github.com.**
  - Effect: The tests use `github.com/NormB/rusqlite` as a dev-dependency,
    since rusqlite 0.41.0 refuses SQLCipher's pragma names; the server builds
    with crates.io rusqlite.
  - Do: Use `cargo vendor` to copy it for offline builds.

### Security

- **A signed vCon's nested layers and deep JSON are read within limits.**
  - Effect: At most 64 layers and 64 levels of arrays and objects are read;
    a deeper body is refused with `too-deep` (422).
  - Limit: `vcon::MAX_SIGNED_LAYERS`, `vcon::MAX_JSON_DEPTH` and
    `vcon::Rejection::TooDeep` name the limits.

[Unreleased]: https://github.com/NormB/vcon-server/compare/v0.7.7...HEAD
[0.7.7]: https://github.com/NormB/vcon-server/releases/tag/v0.7.7
[0.7.6]: https://github.com/NormB/vcon-server/releases/tag/v0.7.6
[0.7.5]: https://github.com/NormB/vcon-server/releases/tag/v0.7.5
[0.7.4]: https://github.com/NormB/vcon-server/releases/tag/v0.7.4
[0.7.3]: https://github.com/NormB/vcon-server/releases/tag/v0.7.3
[0.7.2]: https://github.com/NormB/vcon-server/releases/tag/v0.7.2
[0.7.1]: https://github.com/NormB/vcon-server/releases/tag/v0.7.1
[0.7.0]: https://github.com/NormB/vcon-server/releases/tag/v0.7.0
[0.6.6]: https://github.com/NormB/vcon-server/releases/tag/v0.6.6
[0.6.5]: https://github.com/NormB/vcon-server/releases/tag/v0.6.5
[0.6.4]: https://github.com/NormB/vcon-server/releases/tag/v0.6.4
[0.6.3]: https://github.com/NormB/vcon-server/releases/tag/v0.6.3
[0.6.2]: https://github.com/NormB/vcon-server/releases/tag/v0.6.2
[0.6.1]: https://github.com/NormB/vcon-server/releases/tag/v0.6.1
[0.6.0]: https://github.com/NormB/vcon-server/releases/tag/v0.6.0
[0.5.0]: https://github.com/NormB/vcon-server/releases/tag/v0.5.0
[0.4.27]: https://github.com/NormB/vcon-server/releases/tag/v0.4.27
[0.4.26]: https://github.com/NormB/vcon-server/releases/tag/v0.4.26
[0.4.25]: https://github.com/NormB/vcon-server/releases/tag/v0.4.25
[0.4.24]: https://github.com/NormB/vcon-server/releases/tag/v0.4.24
[0.4.23]: https://github.com/NormB/vcon-server/releases/tag/v0.4.23
[0.4.22]: https://github.com/NormB/vcon-server/releases/tag/v0.4.22
[0.4.21]: https://github.com/NormB/vcon-server/releases/tag/v0.4.21
[0.4.20]: https://github.com/NormB/vcon-server/releases/tag/v0.4.20
[0.4.19]: https://github.com/NormB/vcon-server/releases/tag/v0.4.19
[0.4.18]: https://github.com/NormB/vcon-server/releases/tag/v0.4.18
[0.4.17]: https://github.com/NormB/vcon-server/releases/tag/v0.4.17
[0.4.16]: https://github.com/NormB/vcon-server/releases/tag/v0.4.16
[0.4.15]: https://github.com/NormB/vcon-server/releases/tag/v0.4.15
[0.4.14]: https://github.com/NormB/vcon-server/releases/tag/v0.4.14
[0.4.13]: https://github.com/NormB/vcon-server/releases/tag/v0.4.13
[0.4.12]: https://github.com/NormB/vcon-server/releases/tag/v0.4.12
[0.4.11]: https://github.com/NormB/vcon-server/releases/tag/v0.4.11
[0.4.10]: https://github.com/NormB/vcon-server/releases/tag/v0.4.10
[0.4.9]: https://github.com/NormB/vcon-server/releases/tag/v0.4.9
[0.4.8]: https://github.com/NormB/vcon-server/releases/tag/v0.4.8
[0.4.7]: https://github.com/NormB/vcon-server/releases/tag/v0.4.7
[0.4.6]: https://github.com/NormB/vcon-server/releases/tag/v0.4.6
[0.4.5]: https://github.com/NormB/vcon-server/releases/tag/v0.4.5
[0.4.4]: https://github.com/NormB/vcon-server/releases/tag/v0.4.4
[0.4.3]: https://github.com/NormB/vcon-server/releases/tag/v0.4.3
[0.4.2]: https://github.com/NormB/vcon-server/releases/tag/v0.4.2
[0.4.1]: https://github.com/NormB/vcon-server/releases/tag/v0.4.1
[0.4.0]: https://github.com/NormB/vcon-server/releases/tag/v0.4.0
[0.3.0]: https://github.com/NormB/vcon-server/releases/tag/v0.3.0
[0.2.0]: https://github.com/NormB/vcon-server/releases/tag/v0.2.0
[0.1.0]: https://github.com/NormB/vcon-server/releases/tag/v0.1.0
