+++
title = "How-to guides"
description = "Find the guide for what you want to do: install, store and read vCons, manage keys and tenants, back up, upgrade, and connect other programs."
weight = 13

[extra]
group = "how-to"
+++

Find your task below. Each guide gives the commands in order, and shows what each one
prints. All but the first two expect the server that
[getting started](@/docs/getting-started.md) sets up.

## Start

| I want to … | Guide |
|---|---|
| install the server or the client | [Install](@/docs/install.md) |
| set up a server that is ready to use | [Getting started](@/docs/getting-started.md) |
| store one vCon and read it back | [Store your first vCon](@/docs/first-vcon.md) |
| have a certificate that every client trusts | [Get a Let's Encrypt certificate](@/docs/lets-encrypt.md) |
| run the server with Docker | [Run it in a container](@/docs/container.md) |

## Store and read vCons

| I want to … | Guide |
|---|---|
| send vCons from my own program | [Send vCons from a program](@/docs/producers.md) |
| store a folder of files from another machine | [Use a server from another machine](@/docs/vcon-client.md) |
| store each phone call that sipnab sees | [Store sipnab's calls](@/docs/sipnab.md) |
| find the vCons in which a word was said | [Search vCon text](@/docs/search-text.md) |
| look through vCons in a terminal | [Browse vCons in a terminal](@/docs/tui.md) |
| let an AI agent read vCons | [Connect an AI agent over MCP](@/docs/connect-mcp.md) |
| analyze vCons with DuckDB or Spark | [Export to Parquet](@/docs/export-parquet.md) |

To look through vCons in a browser, open the [console](@/docs/console.md). It needs no setup.

## Decide who may do what

| I want to … | Guide |
|---|---|
| give each program its own key | [Use keys and scopes](@/docs/keys-and-scopes.md) |
| replace a key, or stop one at once | [Revoke and rotate keys](@/docs/rotate-keys.md) |
| keep a second customer's data apart | [Add a second tenant](@/docs/second-tenant.md) |
| let a department manage its own keys | [Administer a tenant with a key](@/docs/tenant-administration.md) |
| limit which keys that department may make | [Roles, scopes and a tenant's role cap](@/docs/roles-and-scopes.md) |
| see who read a vCon | [Read the audit logs](@/docs/read-audit-logs.md) |
| find the vCons of a person | [Find a person](@/docs/vcon-client.md#find-a-person) |
| erase one person's data | [Erase one party's data from a stored vCon](@/docs/erase-party.md) |

## Keep it running

| I want to … | Guide |
|---|---|
| back up every night, and test the restore | [Back up and restore](@/docs/backup-and-restore.md) |
| make backups the server itself cannot open | [Seal backups to a custodian](@/docs/sealed-backups.md) |
| install a new release | [Upgrade](@/docs/upgrading.md) |
| set a rate or a quota for each tenant | [Limit each tenant's requests and storage](@/docs/tenant-limits.md) |
| serve many tenants with less memory | [Bound the open tenants](@/docs/bound-open-tenants.md) |
| make a stolen operator key of no use to the public | [Give operator keys their own listener](@/docs/operator-listener.md) |
| ask several servers at once what needs attention | [Read several servers as a fleet](@/docs/fleet.md) |
| remove the server | [Uninstall vcon-server](@/docs/uninstall.md) |

## Store the data somewhere else

A server keeps everything in one directory unless you change it. That is the right start.

| I want to … | Guide |
|---|---|
| keep the sealed vCons in S3, RustFS or MinIO | [Keep vCons in an S3 bucket](@/docs/s3-storage.md) |
| pack them into fewer, larger files there | [Keep vCons as Parquet files in a bucket](@/docs/parquet-storage.md) |
| keep the catalogs in a database (a preview) | [Keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md); read [its limits](@/docs/postgres-catalog.md#the-limits-of-the-preview) first |
| keep the root key in OpenBao or Vault | [Keep the root key in OpenBao or Vault](@/docs/openbao-transit.md) |

## Meet a rule about cryptography

| I want to … | Guide |
|---|---|
| see that a connection is protected against a later quantum computer | [Post-quantum TLS](@/docs/post-quantum-tls.md) |
| meet the CNSA 2.0 rules, because somebody asks for it | [Use the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md) |

## Preview: features no request uses yet

These guides set up what sign-in will use. No sign-in method exists yet, so today no
request is allowed by a user, a membership or a session.

| I want to … | Guide |
|---|---|
| enter users and give them roles | [Add users and memberships](@/docs/users-and-memberships.md) |
| prepare an address for sessions | [Set a listener's public origin for sessions](@/docs/session-origin.md) |

## When a guide does not work

Each guide ends with its own list of what can go wrong. [Troubleshooting](@/docs/troubleshooting.md)
gathers those lists, and says where to look first. To look up a setting or a route instead,
see the [configuration](@/docs/configuration.md) and the [HTTP API](@/docs/http-api.md).

The guides are [tested](@/docs/development.md#the-how-to-pages-are-tested): their commands
run against a live server, and the test fails when a command prints something else.
