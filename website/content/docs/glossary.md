+++
title = "Glossary"
description = "The words these pages use with a meaning of their own: tenant, the two kinds of key, scope, role, operator, version, warning, hold and more, each with the page that says the rest."
weight = 76

[extra]
group = "reference"
+++

Each word is explained here once, in plain words, with a link to the page
that says the rest. Other pages link here where they first use a word that
you may not know.

If you are new, read these six: [vCon](#vcon), [tenant](#tenant),
[API key](#api-key), [scope](#scope), [version](#version) and
[retention period](#retention-period).

## vCons and their versions

### vCon {#vcon}

A file that holds one conversation: who took part, when, what was said or
written, and what was made of it later. It is JSON text. The format is a
draft of the IETF, the group that also writes the standards for email and
the web. [What a vCon is](@/docs/what-a-vcon-is.md) explains one line by line.

### Draft {#draft}

The text that defines the vCon format, `draft-ietf-vcon-vcon-core`. It is
not finished, so it has numbers. The server takes the format of draft -05,
written `"vcon": "0.5.0"` in the file, and that of draft -04, which has
`0.4.0` there. See
[storing vCons](@/docs/storing-vcons.md#what-is-accepted).

### Producer {#producer}

The program that makes vCons and sends them to the server, such as a
telephone system or a recorder. See
[send vCons from a program](@/docs/producers.md).

### Party {#party}

One person or machine in the conversation. A vCon lists them in `parties`,
and other parts name them by their number in that list, counted from 0.

### Dialog {#dialog}

What was said or written: one recording, one text message, or a note that
a call was not answered. `dialog` is a list of them.

### Session {#session}

In a vCon of 0.5.0, one connection of the conversation, for example one
telephone call: when it began, who was in it, and which entries of `dialog`
belong to it.

A session of the [console](@/docs/console.md) is another thing: the time
in which a user is signed in.

### Analysis {#analysis}

Something that a program made from the conversation later, such as a
transcript or a summary.

### Attachment {#attachment}

A file that belongs to the conversation, such as a contract or an order
form.

### Extension {#extension}

A set of members that the vCon draft does not define. A vCon that uses one
names it in `extensions`.

### uuid {#uuid}

The id of a vCon: 32 hexadecimal digits with four dashes. The producer
makes it. A **version 8 uuid** has the time in its first digits, and the
draft asks for this kind. See
[make a version 8 uuid](@/docs/producers.md#make-a-version-8-uuid).

### Version {#version}

This word has three meanings:

- a **stored version**: what the server keeps for a uuid. If you replace a
  vCon, the server makes a new version and hides the old one. The id of a
  version comes in the header `ETag`. See
  [versions](@/docs/storing-vcons.md#versions);
- the **version of the format**, `"vcon": "0.5.0"` in the file: see
  [draft](#draft);
- the **release** of the server, such as 0.7.4. See
  [what is built](@/docs/status.md) and [upgrading](@/docs/upgrading.md).

### ETag {#etag}

A header of an HTTP answer that names one stored version. You send it back
in `If-Match` when you replace or erase something. If somebody else changed
the vCon since you read it, the server then changes nothing.

### Signed vCon {#signed-vcon}

A vCon packed together with a signature, so that a reader can see who made
it and that nobody changed it. The form is called **JWS**, a standard for
signing JSON. See
[look inside a signed vCon](@/problems/bad-jws.md#look-inside).

### Encrypted vCon {#encrypted-vcon}

A vCon that its producer encrypted before he sent it, so that only those
who have the right key can read it. The form is called **JWE**. The server
encrypts everything that it stores, whether the vCon came encrypted or
not. See [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).

### Warning {#warning}

A note in the answer that the vCon does not follow an advice of the draft.
The vCon is stored all the same. See
[warnings](@/docs/storing-vcons.md#warnings).

### Problem type {#problem-type}

The kind of an error. Each error answer of the server is JSON, and its
member `type` is the address of a help page for this error. The answer as a
whole is called a **problem document**. See
[problem types](@/problems/_index.md).

## Tenants and keys

### Tenant {#tenant}

One customer, department or application whose vCons are kept apart from
those of the others. Each tenant has keys, a retention period and an audit
log of its own. See [tenants and keys](@/docs/tenants-and-keys.md#tenants).

### API key {#api-key}

The secret that a program sends with each request, in the header
`Authorization: Bearer vcs_...`. Many pages say only **key**, or
**token** for the text itself. The server shows it once, when the key is
made, and keeps only a hash of it. There are two kinds: a
[tenant key](#tenant-key) and an [operator key](#operator-key).

### Tenant key {#tenant-key}

This word has two meanings, and each page says which:

- an **API key of a tenant**. It reaches the vCons of this tenant only.
  This is the meaning on the how-to pages. See
  [use keys and scopes](@/docs/keys-and-scopes.md);
- the **encryption key of a tenant**. The server makes it, and
  stores it only encrypted with the [master key](#master-key). This is the meaning in
  [security](@/docs/security.md#keys) and in
  [revoke and rotate keys](@/docs/rotate-keys.md).

### Operator key {#operator-key}

An API key that belongs to no tenant. It has one scope: `admin` manages
tenants and their keys, `metrics` reads the numbers for monitoring, and
`inventory` reads the state of the server. It never reaches a vCon, and
only a command on the server itself makes one.

### Operator {#operator}

The person who runs the server. The **administrator of a tenant** manages
one tenant only, with a key that has the scope `tenant_admin`. See
[administer a tenant with a key](@/docs/tenant-administration.md).

### Operator listener {#operator-listener}

A second address of the server that takes operator keys only. You can put it
into a network of its own. See
[operator listener](@/docs/operator-listener.md).

### Scope {#scope}

One thing that a key may do. A key for a recorder has only `write`, so it
can store vCons and read none. A request without the right scope gets
[`forbidden`](@/problems/forbidden.md). See
[tenants and keys](@/docs/tenants-and-keys.md#keys-and-scopes) for all of
them.

The `scope` of a [consent record](#consent-record) is another thing.

### Key expiry {#key-expiry}

The day from which a key no longer works: 90 days after it was made, unless
you choose another time. See
[key expiry](@/docs/operations.md#key-expiry).

### Role, membership and role cap {#role}

A **membership** puts a user into a tenant and gives him **roles**. Each
role gives one scope. A **role cap** limits which of them a tenant can give.
Users cannot sign in yet, so today only the role cap has an effect: it
limits the scopes that an administrator can give to a new key. See
[roles and scopes](@/docs/roles-and-scopes.md).

## Encryption

### Master key {#master-key}

The key that protects all others: a file with 32 random bytes, which you
make once and the server reads when it starts. **Without it nobody can read
the stored vCons, so keep a copy in a safe place.** Whoever has this file
and the [data directory](#data-directory) can read everything. See
[security](@/docs/security.md#keys).

### Root key {#root-key}

The key at the top. It is the master key, or a key that OpenBao or
HashiCorp Vault protects, if you use one of these programs for secrets. See
[keep the root key in OpenBao or Vault](@/docs/openbao-transit.md).

### Data key {#data-key}

The key of one stored version. The encryption key of the tenant protects it.
When the server erases a version, it destroys this key.

### Wrap and seal {#wrap}

To **wrap** a key is to encrypt it with another key. To **seal** something is
to encrypt it so that a change is noticed when it is opened.

### Memory lock {#memory-lock}

The server asks Linux to keep its memory out of the swap space, because keys
are in it. Linux allows this only up to a limit for each account, so getting
started raises that limit. See
[locked memory](@/docs/operations.md#locked-memory).

### Certificate authority {#certificate-authority}

Who signed the certificate of the server. If you made it yourself, as in
getting started, other programs do not know it, and you give them its file:
`--cacert` for curl, `ca` in a client file.

### Hybrid key exchange {#hybrid}

How a client and the server agree on the key for a TLS connection. Hybrid
means in two ways at once, an old one and one that a quantum computer is not
expected to break. **Post-quantum** is the word for the second kind. See
[post-quantum TLS](@/docs/post-quantum-tls.md).

### CNSA 2.0 {#cnsa}

A list of algorithms that the NSA asks for in systems of the United States
government. You need it only if somebody asks you for it. See
[CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md).

## Keeping and erasing

### Retention period {#retention-period}

How long the server keeps a version that was deleted or replaced. It counts
from the day when the version was stored. See
[retention and holds](@/docs/retention-and-holds.md#the-rule).

### Purge {#purge}

To erase a version for good, after its retention period. A deleted vCon is
hidden at once, and purged later.

### Legal hold {#legal-hold}

A mark on a vCon that says "do not purge this", for example because of a
court case. It stays until somebody with the scope `legal` takes it off. See
[legal holds](@/docs/retention-and-holds.md#legal-holds).

### Erasure of a party {#erasure}

To remove what a vCon holds about one person, and keep the rest. See
[erase one party's data](@/docs/erase-party.md).

### Consent record {#consent-record}

A note beside a vCon that says for which **purposes** the people agreed that
it is used, and whether for the whole vCon or only for the
[masked view](#masked-view). A tenant can ask for one before each read. See
[consent records](@/docs/http-api.md#consent-records).

### Masked view {#masked-view}

A vCon without names, full numbers and content. It shows what kind of
conversation it was. To show one hidden part is called a **reveal**, and it
is written into the audit log. See
[masked view](@/docs/http-api.md#masked-view).

### Audit log {#audit-log}

The list of who did what: each request with a key, also those that were
refused, and what the server did by itself. Each tenant has one, and there
is one for the administration of the server. See
[audit logs](@/docs/audit-logs.md).

### Checkpoint {#checkpoint}

A signed sum over an audit log, which the server makes again and again. If
somebody changes an old record, the sum no longer fits. See
[signed checkpoints](@/docs/audit-logs.md#the-hash-tree-and-signed-checkpoints).

### Sealed backup and custodian {#custodian}

A **sealed backup** is one that the server itself cannot open. A
**custodian** is the person who has the key for it, on another machine. See
[seal backups to a custodian](@/docs/sealed-backups.md).

## The server's files

### Data directory {#data-directory}

The directory in which the server keeps everything, `data_dir` in the
configuration. See
[the data directory](@/docs/operations.md#the-data-directory).

### Catalog {#catalog}

The database of a tenant: which versions there are, their keys, and the
audit log. It is a file in the data directory. As a preview it can be in
[PostgreSQL](@/docs/postgres-catalog.md). A second one, `server.sqlite`, has the tenants and the API keys.
See [on-disk formats](@/docs/on-disk-format.md).

### Object {#object}

The encrypted content of one stored version: a file in the data directory,
or an object in a **bucket**, a storage that speaks the protocol of Amazon
S3. See [keep vCons in an S3 bucket](@/docs/s3-storage.md).

### Parquet {#parquet}

A file format for tables that programs for data analysis read. The server
can export to it. See [export to Parquet](@/docs/export-parquet.md).

## Other programs and protocols

### MCP {#mcp}

The Model Context Protocol. Over it, an AI agent can use tools of another
program. Here the tools store, read and list vCons. See
[connect an AI agent](@/docs/connect-mcp.md).

### Conserver {#conserver}

Another program, which is also called vcon-server. It passes vCons through
steps such as transcription. The two are different: see
[github.com/vcon-dev/vcon-server](https://github.com/vcon-dev/vcon-server).

### sipnab {#sipnab}

A program that listens to telephone calls on a network and writes a vCon for
each. See [store sipnab's calls](@/docs/sipnab.md).
