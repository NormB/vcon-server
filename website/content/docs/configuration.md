+++
title = "Configuration"
description = "Every key of the configuration file, its default, and why the default is what it is."
weight = 68

[extra]
group = "reference"
+++

`vcon-server serve --config <file>` reads one TOML file. A wrong file stops the
start with an error that names the key. A key the server does not know is an
error too, so a misspelled key is never silently ignored.

Durations are whole seconds and sizes are bytes; each must be more than zero.

## Secret files

Every file that holds a secret is held to one rule: `master_key`, `tls.key`,
`storage.s3.secret_access_key_file`, `export.s3.secret_access_key_file`,
`catalog.postgres.password_file` and `catalog.postgres.client_key_file`,
`backup.signing_key`, each file of `decryption.key_dir`, `key_wrap.openbao-transit.token_file` and
`key_wrap.vault-transit.token_file`, the key file `rekey master --new-master`
names, the MCP stdio configuration's `key_file`, and the `key_file` of each
server in the hosts file of `fleet inventory`. Since 0.6.5 so is
`registry.key` in the data directory, the root key as OpenBao or Vault
wrapped it. The server, or the command, stops before it uses
a file that is:

- not a regular file, such as a directory or a FIFO;
- owned by a user other than the one it runs as, or root (a process that
  runs as root may read any owner's file);
- readable, writable or executable by other users, or writable by its
  group: any bit of `0027` in its mode.

`0600`, `0400` and `0640` pass. `0640` is for a file that root owns and the
server's group reads, such as `0640 root:vcon`. `0644`, `0604` and `0660` are
refused. A symbolic link is followed, and the file it names is the one
checked. The error names the key, the file, its mode and the command that
fixes it:

```text
vcon-server: the master key cannot be read: master_key /etc/vcon-server/master.key: other users may read or change the file (mode 0644); run `chmod 600 /etc/vcon-server/master.key`, or `chmod 640 /etc/vcon-server/master.key` for a group that only reads it
vcon-server: the TLS certificate or key cannot be used: tls.key /etc/vcon-server/key.pem: the file is owned by another user, not by the user this runs as (uid 998) or root; run `chown 998 /etc/vcon-server/key.pem` (or `chown root`)
```

To check a host before an upgrade from 0.4.0, see
[upgrade](@/docs/upgrading.md#from-0-4-0-to-0-4-1-the-secret-file-rule).

## Keys

| Key | Meaning | Default |
|---|---|---|
| `listen` | Address and port to serve on, such as `0.0.0.0:8443` | required |
| `data_dir` | Directory holding `server.sqlite` and the tenant directories | required |
| `master_key` | File holding the 32-byte master key, which holds the root key with `key_wrap.backend = "file"`. Since 0.6.2 a key backend holds the root in its place, and `master_key` is then refused | required with `file` (`key_wrap.backend`); refused with a key backend |
| `tls.cert` | PEM certificate chain, or since release 0.7.1 two of them, one with an ML-DSA key and a classical one ([a post-quantum certificate](@/docs/post-quantum-tls.md#a-post-quantum-certificate)). The server speaks HTTPS only, so it does not start without one; [getting started](@/docs/getting-started.md#get-a-certificate) shows how to get one | required |
| `tls.key` | PEM private key, one for each certificate chain | required |
| `tls.profile` | the algorithms every TLS connection may use: `"hybrid"`; since release 0.6.6 `"approved"`, the same without X25519 alone and ChaCha20-Poly1305, which [a later release makes the default](@/docs/post-quantum-tls.md#the-coming-default); or `"cnsa2"` for TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87 only, which needs ML-DSA-87 certificates and refuses S3 and a catalog in PostgreSQL; see [the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md) | `hybrid` |
| `tls.allow_classical_tls` | since release 0.7.1: whether a TLS peer without a post-quantum key exchange is taken, on every listener and every connection the server makes. `false` leaves TLS 1.3 with X25519MLKEM768 or SecP256r1MLKEM768, under `hybrid` and `approved`; `cnsa2` has no classical key exchange either way. See [refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange) | `true` |
| `operator.listen` | Address and port of the operator listener, such as `127.0.0.1:8444`. With it, this address serves operator keys only and `listen` serves tenant keys only (see [the operator listener](@/docs/operator-listener.md)) | none: `listen` serves both |
| `operator.tls.cert` | PEM certificate chain the operator listener presents; set together with `operator.tls.key` | `tls.cert` |
| `operator.tls.key` | PEM private key of the operator listener; set together with `operator.tls.cert` | `tls.key` |
| `public_origin` | The origin a browser reaches `listen` at: `https://`, a host in lower case and, unless it is 443, a port, with nothing after, such as `https://vcon.example.com`. A request by session must come from it (see [sessions](@/docs/session-origin.md)) | none: the listener serves no session |
| `operator.public_origin` | The origin a browser reaches the operator listener at, written as `public_origin` is. Its host must differ from the host of `public_origin`: a browser keeps a session cookie by host and not by port | none: the listener serves no session |
| `retention_default` | Retention period for tenants that set none: years, months or days, written `7y`, `18m` or `90d` | `7y` |
| `purge_interval` | Seconds between purge sweeps | `3600` (1 hour) |
| `rotation_warn` | Seconds the oldest work may wait for key rotation before a warning is logged | `2592000` (30 days) |
| `keys.no_expiry` | Whether a key may be made with no expiry (`"no_expiry": true`, or `key create --no-expiry`). With `false`, such a request is refused with [`bad-expiry`](@/problems/bad-expiry.md), and every new key expires within 365 days. Keys made earlier are not changed | `true` |
| `keys.expiry_warning_days` | Since 0.6.2: how many days before its expiry a key, not revoked, is warned of once a day in the log and counted in `vcon_keys_expiring_soon` (see [key expiry](@/docs/operations.md#key-expiry)), from 1 to 365; any other value is refused at start and by `check`. Release 0.6.1 warns 14 days before and refuses this key | `31` |
| `key_wrap.backend` | The backend that holds the root key: `file`, the master key file `master_key`; or, since 0.6.2, `openbao-transit` or `vault-transit`, a key in the transit engine of OpenBao or HashiCorp Vault, set with its table below and without `master_key`. The data is moved to a backend with `rekey master --to-backend` (see [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md)). Any other name is refused at start, and a key backend's name says it is not in this release. A key backend is refused with the catalogs in PostgreSQL | `file` |
| `key_wrap.start_parallel` | How many tenant keys a start unwraps at once, from 1 to 64 | `8` |
| `key_wrap.idle_close_after` | Seconds, from 1 to 31536000, after which a tenant's Store that no request used is closed and its keys dropped; the next request opens it again; see [bound the open tenants](@/docs/bound-open-tenants.md) | none: a Store stays open |
| `key_wrap.max_open_tenants` | How many tenants' Stores may be open at once, from 1 to 1000000; past it, the least recently used one that no request holds is closed; see [bound the open tenants](@/docs/bound-open-tenants.md) | none: no limit |
| `key_wrap.openbao-transit.address` | Since 0.6.2, the URL of the OpenBao server whose transit engine holds the key: `https://` (or `http://` with `allow_http`), a host and a port, with no path, such as `https://bao.example.com:8200` | required with the table |
| `key_wrap.openbao-transit.mount` | Where the transit engine is mounted: names of letters, digits, `-`, `_` and `.`, joined by `/` | `transit` |
| `key_wrap.openbao-transit.key` | The name of the transit key, of type `aes256-gcm96`: letters, digits, `-`, `_` and `.` | required with the table |
| `key_wrap.openbao-transit.token_file` | File holding the token sent with each request, one line; held to the secret-file rule and read again at each request, so a token an agent renews in the file needs no restart | required with the table |
| `key_wrap.openbao-transit.ca_file` | PEM certificates of the authorities trusted for the service's TLS certificate, in place of the system's | none: the system's authorities |
| `key_wrap.openbao-transit.allow_http` | Accept an `http://` address, for a test service on this machine only (see [plain HTTP](#plain-http-to-a-test-service)) | `false` |
| `key_wrap.openbao-transit.timeout` | Seconds one request to the service may take, from 1 to 300 | `10` |
| `key_wrap.vault-transit.address` | Since 0.6.2, the URL of the Vault server whose transit engine holds the key: `https://` (or `http://` with `allow_http`), a host and a port, with no path, such as `https://bao.example.com:8200` | required with the table |
| `key_wrap.vault-transit.mount` | Where the transit engine is mounted: names of letters, digits, `-`, `_` and `.`, joined by `/` | `transit` |
| `key_wrap.vault-transit.key` | The name of the transit key, of type `aes256-gcm96`: letters, digits, `-`, `_` and `.` | required with the table |
| `key_wrap.vault-transit.token_file` | File holding the token sent with each request, one line; held to the secret-file rule and read again at each request, so a token an agent renews in the file needs no restart | required with the table |
| `key_wrap.vault-transit.ca_file` | PEM certificates of the authorities trusted for the service's TLS certificate, in place of the system's | none: the system's authorities |
| `key_wrap.vault-transit.allow_http` | Accept an `http://` address, for a test service on this machine only (see [plain HTTP](#plain-http-to-a-test-service)) | `false` |
| `key_wrap.vault-transit.timeout` | Seconds one request to the service may take, from 1 to 300 | `10` |
| `audit.checkpoint_interval` | Seconds between runs of the audit checkpoint job, which signs a checkpoint of each audit log that has new records and then a server checkpoint over them all; its first run is this long after the server starts | `60` (1 minute) |
| `audit.close_after` | Seconds a counted audit record stays open before the checkpoint job closes it, so that its count no longer changes | `120` (2 minutes) |
| `audit.signature_algorithm` | What the audit checkpoints are signed with, since 0.7.0: `ed25519`, or the post-quantum `ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87`; see [the signature of a checkpoint](@/docs/audit-logs.md#the-signature-of-a-checkpoint). Servers that share a database must all have the same value, or each makes a new key when it signs after another | `ed25519` |
| `audit.anchor.file` | A file each server checkpoint is appended to, as one line, outside `data_dir` on another disk or a mount that keeps its own copy. At start, a last line newer than the newest server checkpoint the catalog holds, or one that differs from the catalog's, refuses the start. An absolute path; a path inside `data_dir` is refused. Without it, since 0.7.4, each start logs one `WARN` line, since it cannot tell an older registry from the newest (see [the data directory](@/docs/operations.md#the-data-directory)) | none |
| `backup.recipients` | The public keys every backup is sealed to, 16 at most, each as `{ file = "<absolute path>", id = "<96 hex digits>" }`: only the holder of one of their private keys can open a backup. The id is the one `backup keygen` printed, and a file with another key is refused. Needs `backup.signing_key` | none |
| `backup.single_recipient` | Whether one recipient is enough. With one, a lost private key loses every backup | `false` |
| `backup.signing_key` | The file of the private key that signs sealed backups, outside `data_dir`. An absolute path; a path inside `data_dir` is refused | none |
| `backup.require_sealed` | Whether `backup` refuses to write a copy that is not sealed. From 1.0 on, a plain copy is refused unless `false` is written here ([announced](@/docs/stability.md#changes-announced)) | `false` |
| `signatures.trusted_keys` | A file of public keys, a JWK Set, whose signatures count. An absolute path; see [signed vCons](#signed-vcons) | none |
| `signatures.algorithms` | The signature algorithms that count, since 0.7.0: any of `RS256`, `ES256`, `ES384`, `EdDSA`, `ML-DSA-44`, `ML-DSA-65` and `ML-DSA-87`. A trusted key for another one refuses the start. Needs `signatures.trusted_keys` | all of them |
| `signatures.require` | Whether a signed vCon that no trusted key signed is refused with `bad-signature`. With `true`, `signatures.trusted_keys` must be set. An unsigned vCon is still stored: see `signatures.refuse_unsigned` | `false` |
| `signatures.refuse_unsigned` | Since 0.7.2, whether an unsigned vCon is refused too, with `unsigned`. With `true`, `signatures.require` must be `true`; see [only signed vCons](#only-signed-vcons) | `false` |
| `url_fetch.hosts` | The hosts the files a vCon refers to by `url` are fetched from, for a tenant whose `url_fetch` is `require`: a DNS name in lower case, or `*.` and a name for every name under it (not the name itself). With none, nothing is fetched, and such a tenant has every vCon with a `url` refused; see [files at a url](#files-at-a-url) | none |
| `url_fetch.max_bytes` | The largest file fetched; a larger one is not read past that size | `67108864` (64 MiB) |
| `url_fetch.timeout_seconds` | Seconds one fetch may take, its redirects and its body with it | `30` |
| `url_fetch.max_files` | The most files of one vCon fetched; a vCon that refers to more is refused unfetched | `16` |
| `decryption.key_dir` | A directory of each tenant's private key, `<tenant id>.pem`, that its encrypted vCons are opened with so the vCon inside is checked. An absolute path; see [encrypted vCons a tenant's key opens](#encrypted-vcons-a-tenant-s-key-opens) | none |
| `fleet.inventory` | Since 0.6.2, in a build with the cargo feature `fleet` (the release binaries have it): whether the operator listener serves [`GET /admin/inventory`](@/docs/http-api.md#inventory), to an operator key that holds the `inventory` scope, and the first start with it makes `instance.id` in `data_dir`; see [read several servers as a fleet](@/docs/fleet.md). With `false` the path is one no route serves. `true` in a build without the feature is refused at start and by `check` | `false` |
| `fleet.group` | Since 0.6.2: the name the inventory reports this server's group by, so `fleet inventory` compares the releases of each group apart: 1 to 64 ASCII letters, digits, `.`, `_` or `-` | none |
| `recording_law.acknowledged` | Whether you have read the notice on [recording law](#recording-law). With `false`, each start logs it as one `WARN` line. `true` ends that line and changes nothing else; it does not make a recording lawful | `false` |
| `log.catalog_holds` | Since 0.6.3: whether the server logs, once a minute, how long the connections of the tenants' SQLite catalogs were held, one `INFO` line for each job and class of work (see [who holds a catalog](@/docs/operations.md#who-holds-a-catalog)) | `false` |
| `limits.body` | Largest request body, in bytes. It also bounds the body of a request refused before its body is read (401, 403, 413, 429): the server reads and drops up to this many bytes of it, for at most 5 seconds, so the connection ends cleanly and a client still sending reads the answer | `16777216` (16 MiB) |
| `limits.body_memory` | Since 0.7.4: most bytes of bodies the server holds at once, for all requests and both listeners. It must hold a body of `limits.body` twice, and with `url_fetch.hosts` a file of `url_fetch.max_bytes` beside it. See [the bodies held at once](#the-bodies-held-at-once) | `268435456` (256 MiB), or four times that least when it is more |
| `limits.inflated` | Most bytes gzip inflation may produce while one body is checked | `67108864` (64 MiB) |
| `limits.connections` | Most connections a listener holds at once, from 1 to 65536. At that number the listener takes no more until one ends | `512` |
| `limits.workers` | Async worker threads `serve` runs, from 1 to 1024. They handle connections, TLS and requests | one for each CPU, at most `16` |
| `limits.blocking_threads` | Most threads `serve` runs at once for catalog and file work, from 1 to 1024. A call that finds them all busy waits for one. Each thread's stack is locked memory; see [locked memory](@/docs/operations.md#locked-memory) | `128` |
| `limits.csp_reports` | Most [reports of a broken console policy](@/docs/console.md#reports-of-a-broken-policy) a listener takes in one minute, from 1 to 6000; a report past it is refused with 429 | `120` |
| `limits.csp_reports_per_address` | Most such reports a listener takes in one minute from one source address, from 1 to `limits.csp_reports`. Unset, it is 20, or `limits.csp_reports` when that is less | `20` |
| `limits.timeouts.read` | Seconds a request body may take to arrive | `60` |
| `limits.timeouts.handshake` | Seconds a connection may take over its TLS handshake, from 1 to 3600; a connection that takes longer is closed | `10` |
| `limits.timeouts.first_head` | Seconds from the end of the handshake to the whole head of the connection's first request, on HTTP/1.1 and HTTP/2, from 1 to 3600; a connection that has sent no request by then is closed | `30` |
| `limits.timeouts.head` | Seconds an HTTP/1.1 request head may take to arrive, counted from its first bytes, from 1 to 3600; a connection whose head takes longer is closed. The wait for a request is not counted here: it is under `limits.timeouts.idle` | `30` |
| `limits.timeouts.idle` | Seconds a connection that has had a request may wait for the next, from 1 to 3600: an HTTP/1.1 connection between requests, an HTTP/2 connection with no stream open. The connection is then closed, an HTTP/2 connection after a GOAWAY frame. Since 0.7.4 also the seconds a client may leave an answer that is made untaken | `120` |
| `limits.rate.key` | Requests a second one key may make, from 1 to 1000000. A request past it is refused with [`rate-limited`](@/problems/rate-limited.md) before its body is read (see [tenant limits](@/docs/tenant-limits.md)) | none: no limit |
| `limits.rate.key_burst` | Requests one key may make at once above `limits.rate.key`, from 1 to 1000000; set only with `limits.rate.key` | `limits.rate.key` |
| `limits.rate.tenant` | Requests a second all the keys of one tenant may make together, from 1 to 1000000. An operator key has no tenant, so only `limits.rate.key` limits it | none: no limit |
| `limits.rate.tenant_burst` | Requests one tenant may make at once above `limits.rate.tenant`, from 1 to 1000000; set only with `limits.rate.tenant` | `limits.rate.tenant` |
| `limits.quota.bytes` | Most bytes of vCons one tenant may keep: every kept version's body as it was sent, from 1 to 9223372036854775807. A store or replace past it is refused with [`quota-exceeded`](@/problems/quota-exceeded.md), and `vcon-server check` reports each tenant's usage | none: no limit |
| `limits.quota.vcons` | Most vCons one tenant may keep, deleted ones included until they are purged, from 1 to 9223372036854775807. Each of the six `limits.rate` and `limits.quota` values can also be set for one tenant, over this one, with `vcon-server tenant limits` (see [tenant limits](@/docs/tenant-limits.md#set-one-tenant-s-own-limits)) | none: no limit |
| `supported_critical` | Extension names accepted in a vCon's `critical` list, for all tenants | none |
| `mcp.calls_per_second` | MCP tool calls one key may make in each one-second window | `100` |
| `mcp.concurrent` | MCP tool calls running at once on the server | `100` |
| `mcp.response_bytes` | Largest MCP tool result, in bytes; a longer list or vCon comes in pages; with search on, at least `580`, one `vcon_search` answer with one hit | `1048576` (1 MiB) |
| `mcp.write_tools` | From 0.7.0, the MCP tools that change something and are served: any of `vcon_store`, `vcon_replace`, `vcon_delete`, `legal_hold`, `legal_release`, `legal_restore`, `admin_tenant_create`, `admin_tenant_retention`, `admin_tenant_remove`, `admin_key_create` and `admin_key_revoke`; see [tools that write](@/docs/mcp.md#tools-that-write) | none |
| `search.enabled` | Whether `POST /vcons/search` is served and the MCP tool `vcon_search` listed (see [search vCon text](@/docs/search-text.md)). Off, the route answers 404 | `false` |
| `search.max_window_days` | Longest window one search may name, in days, from 1 to 366 | `31` |
| `search.max_scan` | Most vCons one search call scans, from 1 to 10000 | `1000` |
| `search.max_hits` | Most hits one search call answers, from 1 to 1000 | `100` |
| `search.max_bytes` | Most decrypted bytes one search call reads, from 1 to 1073741824 (1 GiB) | `268435456` (256 MiB) |
| `search.max_vcon_bytes` | Largest vCon, inflated, that a search reads, from 1 to `limits.inflated`; a larger one is counted in `skipped.too_large`. Unset, it is 16 MiB, or `limits.inflated` when that is less | `16777216` (16 MiB) |
| `search.max_seconds` | Longest one search call runs, in seconds, from 1 to 30 | `5` |
| `search.per_key_per_minute` | Searches one key may make in a minute, from 1 to 600; one past it is refused with [`search-limited`](@/problems/search-limited.md) | `6` |
| `search.per_tenant_per_minute` | Searches one tenant's keys may make in a minute, from 1 to 6000 | `30` |
| `search.concurrent` | Searches running at once on the server, from 1 to the host's cores; one tenant runs one at a time. One past it is refused with [`search-busy`](@/problems/search-busy.md) | `2`, or `1` on a host with one core |
| `storage.objects` | Where the sealed vCon objects are kept: `local`, beside each tenant's catalog in `data_dir`, or `s3`, in an S3-compatible bucket (see [Storage](#storage)) | `local` |
| `storage.s3.endpoint` | URL of the S3-compatible service, `https://`; absent means AWS S3 for the region | none |
| `storage.s3.region` | Region name, used in request signing | required with `s3` |
| `storage.s3.bucket` | Bucket the objects go in; it must exist | required with `s3` |
| `storage.s3.prefix` | Written before `tenants/` in every object's name, so one bucket can hold more than one server's objects; empty, or ending in `/` and not starting with one | empty |
| `storage.s3.path_style` | Name the bucket in the request path, not in the host name, as RustFS and MinIO are usually set up | `false` |
| `storage.s3.access_key_id` | Access key id; absent means the AWS default credential chain (environment, profile, instance or web identity) | none |
| `storage.s3.secret_access_key_file` | File holding the secret access key; required with `access_key_id` | none |
| `storage.s3.allow_http` | Accept an `http://` endpoint, for a test service on this machine only (see [plain HTTP](#plain-http-to-a-test-service)) | `false` |
| `storage.s3.ca_file` | PEM file of the certificate authorities trusted for an `https://` endpoint, in place of the system's, for a service whose certificate a private CA signed | none |
| `storage.s3.allow_versioning` | Start even though the bucket has versioning on or suspended | `false` |
| `storage.s3.timeout` | Seconds one request to the bucket may take | `30` |
| `storage.parquet.pack_interval` | Seconds from the end of one pack run to the start of the next; the table `[storage.parquet]` turns [Parquet storage](#parquet-storage) on | `300` (5 minutes) |
| `storage.parquet.pack_limit` | Largest sealed object packed into a Parquet file, in bytes; a larger one stays an object | `16777216` (16 MiB) |
| `storage.parquet.reader_grace` | Seconds an older manifest, and a file a compaction merged away, stays after a newer manifest is written, for readers outside the server; a purge that rewrites a pack file deletes them at once | `900` (15 minutes) |
| `export.s3.region` | Region of the S3-compatible service that [`export parquet`](@/docs/export-parquet.md) writes an `s3://` target to; without an `export.s3` table the export uses `storage.s3`'s service and keys | required with `export.s3` |
| `export.s3.endpoint` | As `storage.s3.endpoint`, for the export's service | none |
| `export.s3.path_style` | As `storage.s3.path_style` | `false` |
| `export.s3.access_key_id` | As `storage.s3.access_key_id` | none |
| `export.s3.secret_access_key_file` | As `storage.s3.secret_access_key_file` | none |
| `export.s3.allow_http` | As `storage.s3.allow_http` | `false` |
| `export.s3.ca_file` | As `storage.s3.ca_file` | none |
| `export.s3.timeout` | Seconds one request to the export's service may take | `30` |
| `catalog.backend` | Where the catalogs and the registry are kept: `local`, as SQLCipher files in `data_dir`, or `postgres`, a preview that needs `storage.objects = "s3"` (see [Catalog in PostgreSQL](#catalog-in-postgresql)) | `local` |
| `catalog.postgres.hosts` | Host names or IP addresses of the PostgreSQL servers, tried in order; a DNS name in ASCII (an internationalized name in its `xn--` form) or an address, never a Unix socket | required with `postgres` |
| `catalog.postgres.port` | TCP port of every host | `5432` |
| `catalog.postgres.dbname` | Database name, at most 63 bytes | required with `postgres` |
| `catalog.postgres.user` | Role the server logs in as, at most 63 bytes; not a superuser, without `BYPASSRLS`, not the catalog's owner or a member of it, and a member of `vcon_app` or `vcon_app` itself. `vcon-server migrate` logs in with a copy of the configuration whose role may act as `vcon_owner` | required with `postgres` |
| `catalog.postgres.ca_file` | PEM file of the certificate authorities trusted for the servers' certificates, in place of the system's | none |
| `catalog.postgres.password_file` | File holding the role's password, used only with SCRAM-SHA-256 and channel binding; one line. This key, `catalog.postgres.client_cert_file` or both must be set: a server that asks for neither is not accepted | none |
| `catalog.postgres.client_cert_file` | PEM client certificate chain; required with `client_key_file`, and without `catalog.postgres.password_file` | none |
| `catalog.postgres.client_key_file` | PEM private key of the client certificate | none |
| `catalog.postgres.pool` | Most connections open at once; at least 2, since one holds the locks | `16` |
| `catalog.postgres.connect_timeout` | Seconds a connection, or a wait for a free one, may take | `5` |
| `catalog.postgres.statement_timeout` | Seconds a statement may run (PostgreSQL's `statement_timeout`), at most `2147483` | `30` |
| `catalog.postgres.lock_timeout` | Seconds a statement may wait for a lock (PostgreSQL's `lock_timeout`), at most `2147483` | `10` |

### Connection limits

The four connection limits close a connection that stalls or sits unused,
so that it does not hold a file descriptor for as long as the other side
likes. They and `limits.connections` are new in 0.4.3: release 0.4.2
refuses a configuration that has one of the five keys.
Each limit applies to one part of a connection's life:

1. `handshake`: from the moment the listener takes the connection to the
   end of its TLS handshake.
2. `first_head`: from the end of the handshake to the whole head of the
   first request, on HTTP/1.1 and HTTP/2.
3. `head`: from the first bytes of an HTTP/1.1 request head to its end.
   The first request of an HTTP/1.1 connection is under both `first_head`
   and `head`, so the lesser applies to it.
4. `idle`: from the end of one answer to the next request, on a connection
   that has had at least one request. On HTTP/2 that is the time with no
   stream open; a ping or a settings frame does not start it again.

A request whose head arrived in time may take as long as it needs: no
connection limit runs while the server works on its answer, and the request's
body is under `limits.timeouts.read`. Once an answer is made the client has to
take it: a connection with an answer that the client gives no room at all for
`idle` seconds is closed. The default of 30 seconds for a head is the default
header timeout of hyper, the HTTP library the server is built on.

A connection that reaches `idle` is closed in order. An HTTP/2 connection
is sent a GOAWAY frame with the code `NO_ERROR`, a request that arrives at
that moment is still answered, and the connection is closed five seconds
later if the client has not ended it; that wait has no key. An HTTP/1.1
connection is closed between requests. A client finds the connection
closed and opens another for its next request, as HTTP clients do without
being told. Raise `idle` for clients that keep connections longer between
requests, and lower it to free places sooner.

### The bodies held at once

`limits.body` bounds one body, and a client may send many at a time. So the
server counts the bytes of all bodies it holds, new in 0.7.4:

- the body of each request with a key, from its first byte until the work on it
  has ended, also when the client is gone by then. It counts twice: a body that
  is stored has its sealed copy beside it. A message to `POST /mcp` counts until
  its tool has ended. A body that the route does not take, such as one sent with
  a `GET`, counts only until it has arrived;
- each [vCon](@/docs/glossary.md#vcon) that is read, from before it is read until its answer is sent. The
  MCP tools `vcon_get` and `legal_get` count it until their result is made;
- each vCon that a party is erased from, twice, from before it is read until the
  new version is stored;
- each file it fetches to check a vCon (`url_fetch`);
- what the values of a message to `POST /mcp` take, twice, for as long as the
  message counts. They are the arguments of the tool: a vCon sent as text is one
  value. A message that would take more than its [tenant](@/docs/glossary.md#tenant) may ever hold gets 413
  [`too-large`](@/problems/too-large.md): send the vCon to `POST /vcons`, which
  does not count its values.

These are not counted, so `limits.body_memory` is not a bound on all the memory
of requests:

- the JSON of a vCon while it is read. Its values take at most 64 MiB beside
  the text ([fixed limits](#fixed-limits)), and as many vCons are read at once
  as there are CPUs;
- further copies of the text of a message to `POST /mcp` while it is parsed. That
  is for a moment, and for at most as many messages at once as there are
  `limits.workers`;
- the vCon that a search reads, one for each search that runs, and the one that
  a new vCon with the same uuid is compared with, one for each tenant;
- the answers of lists, searches and the audit logs, each bounded by its page;
- the answers of the MCP tools, each bounded by `mcp.response_bytes`.

At `limits.body_memory` it takes no more: it answers 503
[`unavailable`](@/problems/unavailable.md) with `Retry-After`, 10 to 15 seconds,
at once and without waiting for room. A vCon that has no room is not read, and
the audit log has the read with the status 503. One that does not exist, or that
the [consent record](@/docs/glossary.md#consent-record) keeps from the caller, is answered as always. An MCP tool that
finds no room for a stored vCon or a fetched file gives this problem as its
result, without `Retry-After`.

The room is shared so that no one keeps the others out:

- One tenant may hold half of it, or one of the largest requests when that is
  more. The keys of the operator have as much in the same way.
- Its reads may hold three quarters of that half. The last quarter, or one of
  the largest requests when that is more, is for what it sends, so that a client
  that reads much does not stop its writers.
- A tenant that holds less than one of the largest requests can always have so
  much, also when others hold all of the room. Its reads can have half of that,
  one vCon of `limits.body`. So the server holds at most `limits.body_memory`,
  and one of the largest requests more for each tenant that is active. A message
  to `POST /mcp` near `limits.body` can need more than that, for its values, and
  gets this 503 while others hold the room.
- A vCon stored under a larger `limits.body` can be larger than all of this. It
  is read when its tenant holds nothing else, and then goes past this bound.

Raise `limits.body_memory` for a server that takes many large vCons at the same
time, and [the lock limit](@/docs/operations.md#locked-memory) with it.

An HTTP/2 connection carries at most 100 requests at a time, which has no key; a
client with more waits.

The server reads as many vCons at once as it has CPUs, since reading one takes
a CPU the whole time. The others wait, and their bodies are counted meanwhile.
An erasure is one of them while it works out the new version, and not while it
waits for the [catalog](@/docs/glossary.md#catalog) or the storage. A tenant alone can use every CPU. One that
sends many requests does not keep the others waiting for all of them: only as
many as there are CPUs wait beside those of other tenants, and the rest behind
its own.

### The most connections at once

`limits.connections` bounds how many connections a listener holds at once,
so that connections alone cannot use up the process's file descriptors.
Each listener has that many places of its own: with an
[operator listener](@/docs/operator-listener.md), connections to the
tenant listener take no place from it. Keep the number below the process's
limit on open files (`ulimit -n`, or `LimitNOFILE` in a systemd unit), with
room for the files the server itself opens.

At the limit the listener takes no more connections until one that is held
ends or is closed by a limit above. A connection that arrives then waits in
the system's queue for the listening socket. The server asks the system
for a queue of 128 connections, the number the Rust standard library uses,
and Linux uses the lesser of that and `net.core.somaxconn`. A client in
that queue has a TCP connection and no answer to its TLS hello, so it sees
a connection that is slow to start; `limits.timeouts.handshake` starts for
it only when the listener takes it. When the queue is full as well, Linux
leaves further connection attempts unanswered: on a Linux host with a
queue of 128, 129 connections completed and the rest ended at the client's
own connect timeout. A client that gives up before it is taken costs the
server nothing.

A listener that is full shows in two places:

- The log has a warning, at most one a minute for each listener, with the
  listener's address and the limit:

  ```text
  <time>  WARN vcon_server::api::listen: the listener is full: it holds limits.connections connections and takes no more until one ends listener=0.0.0.0:8443 connections=512
  ```

- The admin audit log counts each time a listener filled, as action
  [`listener_full`](@/docs/audit-log-records.md#every-action): one record for
  each listener and minute, whose `target` is the listener's key (`listen`
  or `operator.listen`) and whose `status` is `null`, since the record
  answers no request. Its `count` is a count of the times the listener
  became full in that minute, not of the connections that waited: a
  listener that takes its last free place is full whether or not another
  connection is waiting behind it. To list them:

  ```sh
  sudo -u vcon vcon-server audit export --admin --config /etc/vcon-server/vcon-server.toml \
    | jq -c 'select(.action == "listener_full") | {at, target, count}'
  ```

A listener that fills now and then under a burst of clients needs nothing.
One that is full minute after minute is either too small for its clients,
in which case raise `limits.connections` and the limit on open files with
it, or is held by connections that do nothing, in which case lower
`limits.timeouts.idle`.

When the system cannot hand the server a connection, such as when the
process is out of file descriptors, the server logs a warning, waits one
second and goes on. That wait has no key.

At start and then each day, `serve` logs a warning while the oldest purge or
tenant removal waiting for [key rotation](@/docs/operations.md#key-rotation)
is older than `rotation_warn`.

## A full file

```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"
retention_default = "7y"
purge_interval = 3600
rotation_warn = 2592000
supported_critical = []

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"

[limits]
body = 16777216
body_memory = 268435456
inflated = 67108864
connections = 512
blocking_threads = 128
csp_reports = 120
csp_reports_per_address = 20

[limits.timeouts]
read = 60
handshake = 10
first_head = 30
head = 30
idle = 120

[mcp]
calls_per_second = 100
concurrent = 100
response_bytes = 1048576

[search]
enabled = false
max_window_days = 31
max_scan = 1000
max_hits = 100
max_bytes = 268435456
max_vcon_bytes = 16777216
max_seconds = 5
per_key_per_minute = 6
per_tenant_per_minute = 30
concurrent = 2
```

A key left out of a table that is present takes its default; the others keep
their written values.

## Storage

Without a `[storage]` table, everything is kept in `data_dir`, as before.
The `[storage]` table is in release 0.4.0 and later; release 0.3.0 refuses
it as an unknown key. With `storage.objects = "s3"`, each version's sealed
object goes to a bucket in an S3-compatible service (RustFS, MinIO or AWS
S3) instead, at `<prefix>tenants/<tenant id>/objects/<version id>`; the
catalogs, the registry, the lock files and the [master key](@/docs/glossary.md#master-key) stay on the host.
An object is the same sealed bytes the server writes to a file: the bucket's
operator sees random names, sizes and times, and no vCon. The how-to [keep
vCons in an S3 bucket](@/docs/s3-storage.md) sets one up step by step. A
file for a server keeping its objects in a RustFS or MinIO bucket:

```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"

[storage]
objects = "s3"

[storage.s3]
endpoint = "https://objects.example.com:9000"
region = "us-east-1"
bucket = "vcon"
path_style = true
access_key_id = "vcon-server"
secret_access_key_file = "/etc/vcon-server/s3.secret"
ca_file = "/usr/local/share/vcon-server/s3-ca.pem"
```

- **Addressing.** RustFS and MinIO name the bucket in the request path, so
  they need `path_style = true`. AWS S3 names it in the host name
  (virtual-hosted style), which is the default; with AWS S3, leave
  `endpoint` out and set `region` to the bucket's region.
- **Keys.** With `access_key_id`, the secret is read from
  `secret_access_key_file` at start: one line, its line ending left out. An
  empty file, or one of more than one line, is refused. Without
  `access_key_id`, the keys come from the AWS default credential chain: the
  `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` variables, the shared
  credentials file, web identity, or the instance's or task's role. The
  role's credentials come over plain HTTP from a link-local address, the one
  place where AWS offers no HTTPS, so since 0.6.6 each start without
  `access_key_id` logs a warning
  ([security](@/docs/security.md#on-the-wire)). No
  secret is logged or put in an error.
- **TLS.** The endpoint must be `https://`. Its certificate is checked
  against the system's certificate authorities, or, with `ca_file`, against
  those in that file only. `allow_http = true` lets an `http://` endpoint
  through, for a test service on this machine
  ([plain HTTP](#plain-http-to-a-test-service)); `ca_file` is refused with
  one.
- **Versioning.** The server refuses to start on a bucket with versioning on
  or suspended unless `allow_versioning` is set: such a bucket keeps a
  purged object's earlier version. That version cannot be opened once its
  row is purged, since the key that opens it was kept only in that row, but
  it stays in the bucket until the bucket's own rules remove it.
- **One server per prefix.** The first server to start on an empty bucket
  and prefix claims it, in `storage.claim` in its data directory and
  `<prefix>vcon-server.claim` in the bucket. Another data directory is
  refused on that prefix, as is any data directory on a prefix that holds
  objects but no claim, because start-up recovery removes every object no
  catalog of its own names. Two servers can share a bucket with a `prefix`
  each.

### Plain HTTP to a test service

The server reaches every service over HTTPS, on this machine too. Any local
program can take the service's port while the service is down, and a container
or an SSH tunnel makes "the same machine" uncertain. For a test service that
has no certificate, `allow_http = true` in its table (`storage.s3`,
`export.s3`, `key_wrap.openbao-transit` or `key_wrap.vault-transit`) accepts
an `http://` address:

- **On this machine only.** From 0.7.0 the address must be in 127.0.0.0/8 or
  be `::1`, for S3 as for a transit engine. A name, `localhost` included,
  counts only if every address it resolves to is one of these; the server
  checks that at each connection, and connects to the address it checked.
  Every other address is refused, private networks included.
- **With a warning.** Since 0.6.6 each start logs one for each such service,
  and since 0.7.0 `rekey master --to-backend` prints one before it sends the
  root key.
- **With no redirect and no proxy.** An answer that names another address is
  not followed, and a proxy that the environment names is not used.

A service on another machine needs a certificate: use its `https://` address,
with `ca_file` for a certificate authority of your own.

### Parquet storage

With a `[storage.parquet]` table as well (it needs `storage.objects =
"s3"`), the server packs the objects in the bucket into Parquet files, one
date of one tenant at a time, at
`<prefix>tenants/<tenant id>/parquet/date=<yyyy-mm-dd>/part-<file id>.parquet`.
Each new version is still written first as its own object, then packed by
the next pack run, which removes the object. Reads by uuid fetch one row of
a file with a ranged read. A purge rewrites the file without the purged
row, deletes the old file and checks that the bucket no longer has it,
before the purge returns. Parquet storage is in release 0.4.0 and later.
The file above, with Parquet storage on:

```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"

[storage]
objects = "s3"

[storage.s3]
endpoint = "https://objects.example.com:9000"
region = "us-east-1"
bucket = "vcon"
path_style = true
access_key_id = "vcon-server"
secret_access_key_file = "/etc/vcon-server/s3.secret"
ca_file = "/usr/local/share/vcon-server/s3-ca.pem"

[storage.parquet]
pack_interval = 300
pack_limit = 16777216
```

- **The bucket.** The server refuses to start with `[storage.parquet]` on
  a bucket with versioning on or suspended, whatever `allow_versioning`
  says, or with Object Lock on: either keeps a deleted file's bytes,
  so a purge could not remove them.
- **What the files hold.** Each row is one version's id, the time it was
  stored and its sealed bytes, and nothing else: no clear column, whatever
  the tenant's metadata level. Queryable columns come from
  [`export parquet`](@/docs/export-parquet.md), which writes them at the
  tenant's level.
- **Manifests and compaction.** Each change of which files hold which rows,
  and each pack run that finds the live versions changed, writes the next
  numbered manifest, `<prefix>tenants/<tenant id>/manifest/<20 digits>.json`,
  naming the files and the live versions. Each pack run merges a date's
  small files into one. A file merged away, and an older manifest, stay for
  `reader_grace` seconds for readers on an older manifest; a purge that
  rewrites a pack file deletes them at once. A replaced or deleted version stays in its file, hidden,
  until retention purges it.
- **No way back.** Once versions are packed, keep `[storage.parquet]`:
  there is no command that turns packed versions back into objects. Without
  the table, `serve` refuses to start while any tenant has a packed version,
  since it would pack no more and its start would no longer refuse a bucket
  with Object Lock or versioning; `check` names each such tenant as a
  problem. See
  [packed versions without the table](@/docs/parquet-storage.md#packed-versions-without-the-table).

## Catalog in PostgreSQL

Preview: with `catalog.backend = "postgres"`, `serve` and every command
read the `[catalog.postgres]` secret files, connect to PostgreSQL over TLS,
check the server, take their locks on the database, and keep the registry
and every tenant's catalog there. Run
`vcon-server migrate` first, with a role that may act as `vcon_owner`, or
a connection refuses the missing schema. `data_dir` is still required: it
holds the lock files and nothing else. From 0.4.6 on, the release
binaries have the `postgres` cargo feature this needs. A build with the
default features stops with `this build has no PostgreSQL support`. The
how-to [keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md) gives
the database's side, each refusal and what it means, and
[the limits of the preview](@/docs/postgres-catalog.md#the-limits-of-the-preview):
read them before setting `catalog.backend`.

```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"

[storage]
objects = "s3"

[storage.s3]
endpoint = "https://objects.example.com:9000"
region = "us-east-1"
bucket = "vcon"
path_style = true
access_key_id = "vcon-server"
secret_access_key_file = "/etc/vcon-server/s3.secret"

[catalog]
backend = "postgres"

[catalog.postgres]
hosts = ["db1.example.com"]
dbname = "vcon"
user = "vcon_app"
ca_file = "/etc/vcon-server/pg-ca.pem"
password_file = "/etc/vcon-server/pg.password"
```

- **TLS only.** There is no `sslmode` key. Every connection is TLS, with
  the server's certificate checked against `ca_file` (or the system's
  certificate authorities without it) and against the host name it was
  reached by. A server that does not offer TLS is refused, and so is a Unix
  socket host.
- **Logging in.** With `password_file`, the server accepts only SCRAM-SHA-256
  with channel binding (`SCRAM-SHA-256-PLUS`), which ties the password
  exchange to this TLS connection; a server that asks for `md5`, `password`
  or no password at all (`trust`) is refused before the password is sent.
  With a client certificate and no `password_file`, a server's `trust` line
  cannot be told from its `cert` line, so check `pg_hba.conf`.
- **Secret files.** `password_file` and `client_key_file` are read once, at
  start, before any connection, and never again: the pool reconnects from
  memory. Each is held to [the secret-file rule](#secret-files).
- **The role.** A superuser, a role with `BYPASSRLS`, and a server in
  recovery (a standby) or with `transaction_read_only` on are refused.

## Where the defaults come from

The size limits were set from a measurement, not guessed: in October 2026,
of vCon files from public datasets and recorded test calls (the files are
not part of this repository). Of the 34,885 measured, the largest was 5,141,813
bytes: a two-minute call with its recording held inline, as an 8 kHz 16-bit
stereo WAV (42,671 encoded bytes a second). Only 26 of their 25,471 recordings
were inline; the other 25,445 were referenced by URL.

- `limits.body` at 16 MiB holds that file three times over, or about six and a
  half minutes of that recording format inline. Longer recordings should be
  sent by URL, or the limit raised.
- `limits.inflated` is four times the body limit, so a vCon accepted plain is
  accepted gzipped too, with room left for gzipped payloads inside signed
  layers. It bounds the work a small, highly compressed body can cause.
- A 16 MiB body arriving within 60 seconds needs about 2.2 Mbit/s.

The server holds each request's body in locked memory while it works on it, and
since 0.7.4 all of them together within
[`limits.body_memory`](#the-bodies-held-at-once). On a host short of memory,
lower both.

The three `mcp` limits are sipnab's defaults for its own MCP server (sipnab
0.6.3: `--mcp-rate-limit-per-peer` 100, `--mcp-max-concurrent` 100, and
answers of at most 1,048,576 bytes). A tool call
past `mcp.calls_per_second` is refused with
[`rate-limited`](@/problems/rate-limited.md), and one past `mcp.concurrent`
with [`at-capacity`](@/problems/at-capacity.md), at once and never queued.

## Fixed limits

Some limits on a body are fixed: no key changes them. A body past one is
refused before anything more of it is read. Since 0.7.4 the `detail` of the
refusal for the number of signatures or recipients says the number and the
limit, and that for the memory of the values says that it is this limit.

| Limit | Value | Counted | Refused with |
|---|---|---|---|
| Signed layers in one body | `64` | JWS objects from the body to the unsigned vCon: `1` for a vCon signed once | [`too-deep`](@/problems/too-deep.md) |
| Arrays and objects open at once | `64` | in each JSON text read on its own: the body, each signed payload; the outer object counts as `1` | [`too-deep`](@/problems/too-deep.md) |
| Signatures in one signed layer | `16` | the entries of `signatures`, since 0.7.3 | [`bad-jws`](@/problems/bad-jws.md) |
| Recipients of an encrypted vCon | `64` | the entries of `recipients`, since 0.7.3 | [`bad-jwe`](@/problems/bad-jwe.md) |
| Memory of the JSON values of one body | `67108864` | bytes that the values take beside the text of their strings, in the body and each signed payload together, since 0.7.4 | [`too-large`](@/problems/too-large.md) |

- **Signed layers.** The vCon core draft (draft -05 section 6.2.3, Long Term
  Archiving of Signed vCons) signs an archived vCon again, as the payload of
  a new JWS, before each signing certificate expires, for archives kept "as long as 10
  years or more" with certificates that last "a few years at best". A
  [signed vCon](@/docs/glossary.md#signed-vcon) encrypted (a JWE) is not opened, so it adds no layer. `64`
  allows a new signature every year for 63 years. Of 51,642 vCons in the
  public datasets measured in October 2026, none was signed; the draft's own
  signed example has one layer.
- **Arrays and objects.** The deepest of those vCons nests 5 deep, and the
  draft's examples 6. `64` is more than ten times that, and below the JSON parser's own
  bound, so a body this deep is told apart from one that is not JSON.
- **Signatures.** Each signature that is checked costs a hash of the whole
  payload. A vCon has one, or a second beside it while algorithms change.
- **Recipients.** A server with a key of its own under `[decryption]` may have
  to try that key for each recipient, which takes some milliseconds each.
  `64` is a copy for everyone in a large call.
- **Memory of the values.** A small value takes many times its text: `{"":0}` is
  seven bytes in a list, and about 700 in memory. So `limits.inflated` alone
  does not bound what a body takes. The server works the memory out from the text before it
  parses it: 96 bytes for an entry of a list, 640 for an object with a member,
  1,384 for every five members after the eleventh, and 32 for a name or a
  string beside its text. Of 22,500 vCons in the public datasets counted in
  December 2026 none takes more than 0.34 MB. 64 MiB is 200 times that. It holds
  a transcript of about 75,000 words, each an object with its times: eight hours
  of speech.

Since 0.7.5 the number of erasures of a party that run at once is fixed too: 16
for each tenant, or one for each CPU on a server with more than 16. One more is
answered 503 [`unavailable`](@/problems/unavailable.md) with `Retry-After`,
erases nothing and is recorded. The erasures of one tenant write one after the
other, so more at once would end no sooner.

A vCon stored before 0.7.3 that is past the limits on signatures and recipients
stays and is read as before. Replacing it is held to them. A vCon stored before
0.7.4 that is past the limit on the memory of the values stays too, and is
answered as it was stored. Its [masked view](@/docs/glossary.md#masked-view) shows it as not readable, a search
counts it as `too_large`, and a party cannot be erased from it.

The other JSON that a route takes, such as settings, a consent record or an
erasure, may take 1 MiB in the same count. Such a body has some ten values. Past
it the answer is [`invalid-body`](@/problems/invalid-body.md).

A `crit` header is refused whatever it lists, since the server knows no
such extension; since 0.7.3 a list of more than 16 names is refused for its length.

Where signatures are checked, a signature that names its key with `kid` is
tried on that key. One that does not is tried on the trusted key that its first
`x5c` certificate holds, then on the others of its algorithm. Each try costs a
hash of the whole payload, so since 0.7.4 at most 64 keys are tried for one
vCon, beyond the first for each signature. Past that it is refused as
[`bad-signature`](@/problems/bad-signature.md).

Each layer is read in turn, not by recursion, so the stack a request needs
does not grow with the layers.

## Durability

No key changes how a commit reaches the disk, or turns its sync off: a
request is answered only after its commit is synced.
[Durability](@/docs/durability.md) says how the SQLite catalog syncs its
commits and what a crash keeps.

## Retention periods

A period is a whole number, with no leading zero, followed by `y`, `m` or `d`. It is counted in
calendar units from the moment a version was stored, in UTC; a day past the
end of a month clamps, so a version stored on 29 February with a period of
`1y` falls due on 28 February. `0d` is allowed: a deleted vCon is then
purged as soon as it is deleted, unless it is under a [legal hold](@/docs/glossary.md#legal-hold). See [retention and legal holds](@/docs/retention-and-holds.md).

## Extensions in `critical`

A vCon may list, in `critical` (or `must_support`, its older name), extensions
a reader must understand. vcon-server refuses such a vCon with
[`unsupported-extension`](@/problems/unsupported-extension.md) unless every
name is in `supported_critical`. Name an extension there only if storing it
unread is right for you: the server never interprets vCon content.

## Rules a tenant may relax

Two rules of the vCon's draft are relaxed per tenant, not in this file,
for producers written before the server checked them: a tenant
administrator sets `unversioned_vcons` to `accept` to store a vCon with
no `vcon` member, and `unlisted_members` to `accept` to store a 0.5.0
vCon with a member no draft defines that `extensions` does not account
for. Both are `refuse` while unset, and a vCon taken under either gets a
warning. See [the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)
and [storing vCons](@/docs/storing-vcons.md#members-no-draft-defines).

## Signed vCons

By default the server stores a signed vCon without checking its signature.
With `signatures.require = true`, it checks the signatures of each signed
vCon it is asked to store, over HTTP or MCP, and refuses one that no trusted
key signed with [`bad-signature`](@/problems/bad-signature.md) (422). It says
nothing of an unsigned vCon, which is stored as before; to refuse those too,
see [only signed vCons](#only-signed-vcons).

`signatures.trusted_keys` names a JWK Set (RFC 7517) of public keys: `RSA`
keys of 2048 to 8192 bits, `EC` keys on `P-256` or `P-384`, and `OKP` keys
on `Ed25519`, used with `RS256`, `ES256`, `ES384` and `EdDSA`; and, from
0.7.0, `AKP` keys, used with `ML-DSA-44`, `ML-DSA-65` and `ML-DSA-87` (see
[post-quantum signatures](#post-quantum-signatures)). `RS256` is
the algorithm the vCon core draft recommends. A vCon verifies when one of
its signatures names an algorithm and a `kid` that a trusted key has, or no
`kid` and an algorithm that a trusted key has, and the signature is that
key's own. A signature that names another algorithm, `none` included, never
verifies. Since release 0.7.1, neither does one whose header has a `crit`
parameter: it names extensions that a reader must know
([RFC 7515](https://www.rfc-editor.org/rfc/rfc7515#section-4.1.11)), and the
server knows none. Each signature is judged alone, so one that cannot be used
takes nothing from a good one beside it.

A signature is read as
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
writes it (sections 6.2.1 and 6.2.2):

- The algorithm and `kid` are read from the protected header, which the
  signature covers, or else from `header`. A trusted key is used with its
  own algorithm only, so an `alg` in `header` selects among the trusted
  keys and can do no more.
- A signature with no `protected` member, or with one that is empty text,
  is verified over an empty protected header: every parameter is then in
  `header`.
- A signature object with no `header` or no `signature`, with a `protected`
  member that decodes to an empty object, or with a name in both headers,
  never verifies.

From 0.7.2, [`vcon-server jwk`](@/docs/command-line.md#the-key-of-a-signer)
makes the file from the signers' keys or certificates in PEM.

Only the outermost signature layer of a vCon signed more than once is
checked, and the stored body stays exactly as received. A start refuses a
key file that cannot be read or holds an unusable key: an `RSA` key outside
2048 to 8192 bits, or one whose `n` or `e` starts with a zero octet.

The check is on storing only: a signed vCon stored before it was turned on is
read as before, and the key set is read at start, so changing it takes a
restart.

With or without this setting, every signed vCon the server is asked to
store must carry the members and headers the vCon draft asks of a
signature: `alg`, and `x5c` or `x5u` in the signature's `header`, beside
the `kid` a trusted key is found by. See
[the members and headers of a signed or encrypted vCon](@/docs/storing-vcons.md#the-members-and-headers-of-a-signed-or-encrypted-vcon).

An encrypted vCon holds its signature where the server cannot see it. With
`signatures.require = true` it is refused with
[`encrypted-refused`](@/problems/encrypted-refused.md) (422), unless its
tenant's setting `encrypted_vcons` is `accept`; see
[encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).

### Only signed vCons

`signatures.require` alone does not stop a producer that leaves the signature
out: the vCon is then unsigned, and is stored. Since 0.7.2,
`signatures.refuse_unsigned = true` refuses it with
[`unsigned`](@/problems/unsigned.md) (422), so every vCon the server can read
was signed by a trusted key when it was stored:

```text
[signatures]
trusted_keys = "/etc/vcon-server/trusted-keys.jwks"
require = true
refuse_unsigned = true
```

It needs `signatures.require = true`: a start with it alone is refused, since it
would take a vCon signed by anyone. What it does not do:

- **An encrypted vCon that the server cannot open** is not judged by it. It is
  refused with [`encrypted-refused`](@/problems/encrypted-refused.md), or stored
  unchecked when its tenant's `encrypted_vcons` is `accept`. Where the server has
  the tenant's key in `[decryption]`, the vCon inside must be signed by a trusted
  key.
- **A vCon stored before** it was turned on stays, and is read as before.
- **What the server writes itself** is not signed: erasing a party makes a new
  version of an unsigned vCon, and `recheck --apply` a 0.5.0 one.

### Post-quantum signatures

From release 0.7.0 a signed vCon may be signed with ML-DSA, the signature of
[FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) that is made to resist
a quantum computer. Its names in a JWS and its keys in a JWK Set are those of
[RFC 9964](https://www.rfc-editor.org/rfc/rfc9964): a key has `kty` `AKP`,
its `alg` (`ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87`), which is required, and
its public key in `pub`.

To accept post-quantum signatures alone:

```text
[signatures]
trusted_keys = "/etc/vcon-server/trusted-keys.jwks"
algorithms = ["ML-DSA-65", "ML-DSA-87"]
require = true
```

- `algorithms` says which signatures count, whoever made them. One by
  another algorithm never verifies, and the refusal says that its algorithm
  is not allowed; there is no fallback to it. Without `require` such a vCon
  is stored all the same, recorded as `unverified`.
- A trusted key for an algorithm that is not allowed refuses the start, since
  it could never verify anything.
- A vCon can carry two signatures, one with `RS256` and one with ML-DSA. A
  reader that does not know ML-DSA checks the first.
- The vCon core draft says that `alg` SHOULD be `RS256`, so a vCon without
  such a signature is stored with the warning `6.2.2-should-rs256`.

The answer to a store of a signed vCon names the algorithm in the header
`Vcon-Signature`, for example `ML-DSA-65;check=verified`, as the log and
the [audit record](@/docs/audit-log-records.md) do.

The encryption of vCons stays classical: no standard says how a JWE carries
ML-KEM. The IETF's draft for it covers COSE alone since July 2026, and this
server makes no format of its own.

## Files at a url

A tenant whose setting `url_fetch` is `require` has the server fetch each
file a vCon refers to by `url`, and hold it to its `content_hash`, its
media type and the channels of a recording; see
[storing vCons](@/docs/storing-vcons.md#files-at-a-url). The keys of
`[url_fetch]`, in the table above, say where and how much the server
fetches, for every tenant, such as
`hosts = ["media.example.com", "*.recordings.example.net"]`.

A fetch is held to more than those keys: HTTPS only, checked against the
system's certificate authorities under the server's `tls.profile`, and
never through a proxy; a host that is,
or resolves to, an address that is not public (loopback, private,
link-local, shared, documentation, multicast or reserved, of IPv4 or IPv6,
an IPv4 address inside IPv6 judged as IPv4) is refused, and the
connection goes to the addresses that were checked, so a name cannot be
pointed elsewhere between the check and the fetch; a redirect is followed
only to the same host and port over HTTPS, five at most. A fetch that
fails refuses the vCon with [`url-unfetched`](@/problems/url-unfetched.md)
(422); the URL is never logged. The table is read at start, so a change
takes a restart.

## Encrypted vCons a tenant's key opens

By default the server holds no key that opens an encrypted vCon, and
stores one unread or refuses it by the tenant's setting
[`encrypted_vcons`](@/docs/storing-vcons.md#encrypted-vcons). An operator
who holds a tenant's private key may give it to the server, so that each
encrypted vCon of that tenant is opened and the vCon inside checked, with
`key_dir = "/etc/vcon-server/decryption"` in a `[decryption]` table.

The directory holds one file for each such tenant, named for the tenant's
id, such as `0123456789abcdef0123456789abcdef.pem`: an RSA private key of
2048 to 8192 bits in PKCS #8 PEM (`-----BEGIN PRIVATE KEY-----`), for
`RSA-OAEP`, the algorithm the vCon draft recommends (6.3.3), or
`RSA-OAEP-256`, with `A256CBC-HS512` (6.3.1). Each file is a [secret file](#secret-files).
A start refuses a file with another name, or one that holds no such key; the
error names the file and nothing of the key. A tenant without a file is as
before. The directory is read at start, so a change takes a restart.

Then an encrypted vCon of that tenant, unless its `encrypted_vcons` is
`refuse`, is decrypted in memory and refused unless:

- the key opens it, and its tag shows it authentic, and, since release 0.7.1,
  no header has a `crit` parameter, since the server knows no extension;
  otherwise [`undecryptable`](@/problems/undecryptable.md) (422);
- the vCon inside is signed, as the draft says a vCon is signed, then
  encrypted (6.3); otherwise [`bad-jwe`](@/problems/bad-jwe.md);
- its `uuid` is the one in the unprotected header (6.3.1); otherwise
  [`uuid-mismatch`](@/problems/uuid-mismatch.md);
- it keeps every rule of its version, `critical` and the tenant's relaxed
  rules as for any vCon, and the checks in force: `analysis_sources`,
  `voice_metadata`, `url_fetch` and `signatures.require`.

Its warnings are answered as any vCon's. The ciphertext is what is stored,
as received; the plaintext is never written, logged or kept, and is zeroed
once checked. Such a vCon is not counted or logged as stored unchecked.

## Recording law

Recording conversations and keeping them is regulated. Whoever runs the
server is responsible for determining that storing their conversations is
lawful where they and each party are.
[Recording and data-protection law](@/docs/recording-law.md) lists the
rules by jurisdiction, with their sources; it is not legal advice.

The server says so where its operator reads. Until the configuration
acknowledges it, each start of `serve` logs one `WARN` line on standard
error, after its `serving` line:

```text
2026-12-14T21:30:00.123456Z  WARN vcon_server::recording_law: recording conversations and keeping them is regulated: you are responsible for determining that storing yours is lawful where you and each party are; see https://vcon-server.com/docs/recording-law/ (not legal advice); to end this warning set recording_law.acknowledged = true in the configuration, which records that you have read it and does not make a recording lawful
```

Once you have read that page and answered its questions for the
conversations you store, add this table to the configuration and restart
the server:

```text
[recording_law]
acknowledged = true
```

The setting records that you have read the notice, and ends the line. It
changes nothing else the server does, it is sent nowhere, and it does not
make a recording lawful. No other key, flag or environment variable ends
the line. `vcon-server serve --help` says the same after its options, and
no other command logs it.
