# The Debian images of the how-to scenarios whose subject is the server, not
# its install (scripts/docs_test.py, Scenario.image). Each holds the packages
# the scenario's pages install, installed as the pages install them, and then
# has no package source: a page's `apt-get update` reads nothing and its
# `apt-get install` finds each package already installed, with no network.
# A page that names a package this file leaves out fails at that step with
# "Unable to locate package". The install paths (install.md) run on the
# distribution's own image and its mirrors instead.
FROM debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2 AS base
# getting-started.md (every scenario), and unzip for s3-storage.md and
# export-parquet.md.
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq sudo curl openssl jq ca-certificates procps unzip >/dev/null

# The foreground scenario: no systemd.
FROM base AS foreground
RUN rm -rf /var/lib/apt/lists/* /etc/apt/sources.list /etc/apt/sources.list.d/*

# Debian with systemd as its init, and nothing else the pages would install.
FROM base AS systemd-base
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends systemd systemd-sysv dbus >/dev/null
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]

# The systemd, s3, s3-minio and parquet scenarios.
FROM systemd-base AS systemd
RUN rm -rf /var/lib/apt/lists/* /etc/apt/sources.list /etc/apt/sources.list.d/*

# The lets-encrypt scenarios: certbot and its RFC 2136 plugin
# (lets-encrypt.md), and the runner's stand-in for Let's Encrypt, Pebble
# with BIND (docs_test.py, ACME_SETUP).
FROM systemd-base AS acme
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y -qq certbot python3-certbot-dns-rfc2136 pebble bind9 >/dev/null \
 && rm -rf /var/lib/apt/lists/* /etc/apt/sources.list /etc/apt/sources.list.d/*

# The postgres scenario: PostgreSQL 18 from the PostgreSQL project's apt
# repository, added and installed as postgres-catalog.md does.
FROM systemd-base AS postgres
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y -qq postgresql-common >/dev/null \
 && /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y >/dev/null \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq postgresql-18 >/dev/null \
 && rm -rf /var/lib/apt/lists/* /etc/apt/sources.list /etc/apt/sources.list.d/*

# The sipnab scenario (sipnab.md): libpcap, which sipnab's Debian package
# depends on, and SIPp, which makes the page's test call. The page installs
# sipnab's own package from its GitHub release, through the runner's mirror.
FROM systemd-base AS sipnab
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y -qq libpcap0.8t64 sip-tester >/dev/null \
 && rm -rf /var/lib/apt/lists/* /etc/apt/sources.list /etc/apt/sources.list.d/*
