+++
title = "Run it in a container"
description = "Run vcon-server with Docker Compose: take the image or build one from a checked release, keep the data in volumes, make the first keys, start it, back it up, and update it. Plain docker run works too."
weight = 29

[extra]
group = "how-to"
recording_law = true
+++

This page starts the server as a Compose service. At the end you have one container that starts again after a
reboot, and three volumes that hold everything worth keeping:

| Volume | Holds | If you lose it, you lose |
|---|---|---|
| `vcon-etc` | the configuration, the certificate and the [master key](@/docs/glossary.md#master-key) | every vCon, because nothing else opens them |
| `vcon-data` | the vCons, the keys and the logs, all encrypted | what was stored since the last backup |
| `vcon-backup` | the backups | nothing, while the server is well |

**One thing is different from other containers.** The server locks its memory, so that no key can reach the swap
space, and it refuses to start if it cannot. Docker sets a low limit for that, and nothing inside a container can
raise it. So the service needs `ulimits: memlock: -1`, and each `docker run` needs `--ulimit memlock=-1`.

## Before you start

- Docker with Compose, and a user that may run it (a member of the `docker` group, or
  root). `docker compose version` answers.
- `openssl`, `curl` and `jq` on the host, for the certificate and the checks.
  On Debian or Ubuntu: `sudo apt-get install -y openssl curl jq`.
- One shell for every step: later steps use variables that earlier steps set.

Work in a new directory:

```sh
mkdir vcon-container && cd vcon-container
```

## Get the image

Say which release you want. `export` is for Compose, which reads `VERSION` later:

```sh
VERSION=0.7.7
export VERSION
```

Then take the published image, or build one yourself. Both hold the same program.

### Take the published image

From 0.7.8 on, each release has its image on GitHub's registry, `ghcr.io/normb/vcon-server`, for amd64 and arm64. For an
older release, [build it](#build-the-image). Name a version always, because there is no tag `latest`:

<!-- docs-test: since 0.7.8 -->
```sh
docker pull -q ghcr.io/normb/vcon-server:$VERSION
docker tag ghcr.io/normb/vcon-server:$VERSION vcon-server:$VERSION
```

The second name is the one this page uses, so go on with [the volumes](#make-the-volumes). To check that the release
workflow of this project made the image, ask GitHub, with its program `gh` and your account there:

<!-- docs-test: skip it needs an account at GitHub -->
```sh
gh attestation verify oci://ghcr.io/normb/vcon-server:$VERSION --repo NormB/vcon-server \
  --signer-workflow NormB/vcon-server/.github/workflows/release.yml
```

It holds the same as the image below, and a health check: `docker ps` says `healthy` when the port takes connections.
The check asks port 8443. If `listen` has another one, give the service `environment: {VCON_HEALTH_PORT: "<port>"}`.

The image needs nothing that Docker gives beyond the memory lock, and each release is tried so. You can take the rest away
in `compose.yaml`:

```yaml
    read_only: true
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
```

The image has Debian's packages of the day of its release, and the image of an older release is never built again. For the
newest packages, take the next release or build the image yourself.

### Build the image

Save this as `Dockerfile`. The first stage downloads the release for the
build host's CPU and checks it against `SHA256SUMS.txt`. The build stops if
the checksum does not match. The second stage holds only Debian's base, the
binary and the `vcon` account:

<!-- docs-test: file Dockerfile -->
```dockerfile
FROM debian:trixie-slim AS download
ARG VERSION
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends curl ca-certificates >/dev/null
WORKDIR /download
RUN archive="vcon-server-${VERSION}-$(uname -m)-unknown-linux-gnu.tar.gz" \
 && curl -fsSLO "https://github.com/NormB/vcon-server/releases/download/v${VERSION}/${archive}" \
 && curl -fsSLO "https://github.com/NormB/vcon-server/releases/download/v${VERSION}/SHA256SUMS.txt" \
 && sha256sum -c SHA256SUMS.txt --ignore-missing \
 && tar -xzf "${archive}" \
 && mv "${archive%.tar.gz}/vcon-server" /download/vcon-server

FROM debian:trixie-slim
COPY --from=download /download/vcon-server /usr/local/bin/vcon-server
RUN useradd --system --user-group --uid 10001 --no-create-home --home-dir /var/lib/vcon-server \
      --shell /usr/sbin/nologin vcon \
 && install -d -m 0700 -o vcon -g vcon /var/lib/vcon-server /etc/vcon-server /backup
USER vcon
EXPOSE 8443
ENTRYPOINT ["vcon-server"]
CMD ["serve", "--config", "/etc/vcon-server/vcon-server.toml"]
```

Build it, naming the version:

```sh
docker build -q --build-arg VERSION=$VERSION -t vcon-server:$VERSION . >/dev/null
docker run --rm vcon-server:$VERSION -V
```

```text
vcon-server <version>
```

`docker build` without `-q` shows each step, and `sha256sum` prints the
archive's name and `OK`.

## Make the volumes

Three named volumes hold what must outlive a container: the configuration
with the master key, the data directory, and the backups. A named volume
takes the owner and the mode of the image's directory the first time a
container mounts it, so each starts out owned by `vcon` with mode `0700`:

```sh
docker volume create vcon-etc >/dev/null
docker volume create vcon-data >/dev/null
docker volume create vcon-backup >/dev/null
docker volume inspect vcon-etc vcon-data vcon-backup | jq -r '.[].Name'
```

```text
vcon-etc
vcon-data
vcon-backup
```

Keep `vcon-etc` and `vcon-backup` apart when you copy them off the host: one
holds the master key, the other holds data that the master key opens.

## Fill the configuration volume

`vcs` runs a `vcon-server` command in a new container with the three volumes
and the memory-lock limit, as `vcon`. The steps below use it:

```sh
vcs() {
  docker run --rm -i --ulimit memlock=-1 \
    -v vcon-etc:/etc/vcon-server -v vcon-data:/var/lib/vcon-server -v vcon-backup:/backup \
    "$@"
}
```

Make the master key inside the volume, so it never sits on the host:

```sh
vcs --entrypoint sh vcon-server:$VERSION -c \
  'head -c 32 /dev/urandom > /etc/vcon-server/master.key && chmod 0400 /etc/vcon-server/master.key'
```

Make a certificate for the name clients use, here a self-signed one for
`vcon.example.com` (see [getting started](@/docs/getting-started.md#get-a-certificate)
for its extensions), and copy it in with the private key:

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 30 \
  -subj /CN=vcon.example.com -addext subjectAltName=DNS:vcon.example.com \
  -addext basicConstraints=critical,CA:FALSE -addext keyUsage=critical,digitalSignature -addext extendedKeyUsage=serverAuth \
  -keyout privkey.pem -out fullchain.pem 2>/dev/null
vcs --entrypoint sh vcon-server:$VERSION -c 'cat > /etc/vcon-server/cert.pem' < fullchain.pem
sudo install -d -m 0755 /usr/local/share/vcon-server
sudo install -m 0644 fullchain.pem /usr/local/share/vcon-server/container-ca.pem
vcs --entrypoint sh vcon-server:$VERSION -c 'umask 077; cat > /etc/vcon-server/key.pem' < privkey.pem
rm privkey.pem
```

The copy at `/usr/local/share/vcon-server/container-ca.pem` is for clients on
this host. "Remove everything" deletes it.

Write the configuration, the same as on a host, and copy it in. The last command shows what is there:

<!-- docs-test: file vcon-server.toml -->
```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"
```

```sh
vcs --entrypoint sh vcon-server:$VERSION -c 'cat > /etc/vcon-server/vcon-server.toml' < vcon-server.toml
vcs --entrypoint ls vcon-server:$VERSION -l /etc/vcon-server | awk 'NR > 1 { print $1, $3, $NF }'
```

```text
-rw-r--r-- vcon cert.pem
-rw------- vcon key.pem
-r-------- vcon master.key
-rw-r--r-- vcon vcon-server.toml
```

## Make the first tenant and its keys

`tenant create` runs only while no server does, so make the first [tenant](@/docs/glossary.md#tenant)
before you start one:

```sh
TENANT=$(vcs vcon-server:$VERSION tenant create acme --config /etc/vcon-server/vcon-server.toml | jq -r .id)
OPS=$(vcs vcon-server:$VERSION key create --operator --label ops --config /etc/vcon-server/vcon-server.toml | jq -r .token)
MONITOR=$(vcs vcon-server:$VERSION key create --operator --scope metrics --label monitor \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
vcs vcon-server:$VERSION key list --config /etc/vcon-server/vcon-server.toml | jq -c '{label, scopes}'
```

```text
{"label":"ops","scopes":["admin"]}
{"label":"monitor","scopes":["metrics"]}
```

## Start it with Compose

Save this as `compose.yaml`. The volumes are the ones made above, so Compose uses them as they are
(`external: true`):

<!-- docs-test: file compose.yaml -->
```yaml
services:
  vcon-server:
    image: vcon-server:${VERSION}
    container_name: vcon-server
    restart: unless-stopped
    ulimits:
      memlock: -1
    ports:
      - "8443:8443"
    volumes:
      - vcon-etc:/etc/vcon-server
      - vcon-data:/var/lib/vcon-server
      - vcon-backup:/backup
volumes:
  vcon-etc:
    external: true
  vcon-data:
    external: true
  vcon-backup:
    external: true
```

Start it, and wait until its log says that it is ready:

```sh
docker compose up -d --quiet-pull 2>/dev/null
timeout 30 sh -c 'until docker logs vcon-server 2>&1 | grep -q "purge sweep"; do sleep 1; done'
docker logs vcon-server 2>&1 | grep vcon_server::serve
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
<time>  INFO vcon_server::serve: purge sweep purged=0 <the other counts>
```

## Check that it answers

The certificate is for `vcon.example.com`, a name that no DNS knows. `ask` is `curl` that looks for that name on this
host and trusts the certificate:

```sh
ask() {
  curl -sS --cacert /usr/local/share/vcon-server/container-ca.pem \
    --resolve vcon.example.com:8443:127.0.0.1 "$@"
}
ask https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

## Run commands beside it

The commands that run beside the server run in its container with
`docker exec`. They take the container's memory-lock limit and its user:

```sh
WRITER=$(docker exec vcon-server vcon-server key create --tenant "$TENANT" --scope write --label recorder-1 \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
docker exec vcon-server vcon-server key list --tenant "$TENANT" --config /etc/vcon-server/vcon-server.toml | jq -r .label
```

```text
recorder-1
```

Now [store your first vCon](@/docs/first-vcon.md). It works the same against this server, with `ask` in place of
`curl -sS`.

## Back it up

`backup` writes into the backup volume while the server runs:

```sh
BACKUP=/backup/data-$(date -u +%Y%m%dT%H%M%SZ)
docker exec vcon-server vcon-server backup "$BACKUP" --config /etc/vcon-server/vcon-server.toml \
  | jq -c '{tenants, tries, versions}'
```

```text
vcon-server: warning: this backup is not sealed: <what that means, and where to read on>
{"tenants":1,"tries":1,"versions":0}
```

The warning says that this copy is a plain one: see
[seal backups to a custodian](@/docs/sealed-backups.md).

Copy the backup volume off the host, and the master key apart from it.
`docker run --rm -v vcon-backup:/backup debian:trixie-slim tar -C /backup -c .`
writes the volume to standard output as a tar archive. See
[back up and restore](@/docs/backup-and-restore.md) for the restore.

## Stop it and start it

`docker stop` sends SIGTERM. A purge sweep or pack run that is going
finishes the item it is on and starts no other, and
`docker stop -t <seconds>` sets how long Docker waits for that before it
kills the container; see
[stopping](@/docs/operations.md#stopping). The server logs `stopped` and
exits:

```sh
docker stop vcon-server >/dev/null
docker logs vcon-server 2>&1 | grep -c 'vcon_server::serve: stopped'
```

```text
1
```

The data stays in its volume. Start the same container again:

```sh
docker start vcon-server >/dev/null
for try in $(seq 30); do
  ask -o /dev/null https://vcon.example.com:8443/health 2>/dev/null && break
  sleep 1
done
ask https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

## Move to a new release

Read [what is different](@/docs/upgrading.md) in it, and make a backup. Then set the new number, build the image or
[take the published one](#take-the-published-image), and start the service again. The volumes stay as they are:

<!-- docs-test: skip there is one version on this page -->
```sh
export VERSION=<the new version>
docker build -q --build-arg VERSION=$VERSION -t vcon-server:$VERSION . >/dev/null
docker compose up -d
```

## Or with docker run

The same container without Compose. First remove the one that Compose made. The volumes stay:

```sh
docker compose down 2>/dev/null
docker run -d --name vcon-server --restart unless-stopped --ulimit memlock=-1 -p 8443:8443 \
  -v vcon-etc:/etc/vcon-server -v vcon-data:/var/lib/vcon-server -v vcon-backup:/backup \
  vcon-server:$VERSION >/dev/null
for try in $(seq 30); do
  ask -o /dev/null https://vcon.example.com:8443/health 2>/dev/null && break
  sleep 1
done
ask https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

## Without the memory-lock limit

A container started without `--ulimit memlock=-1` cannot lock the memory,
and every command, `serve` included, refuses:

<!-- docs-test: exit 1 -->
```sh
docker run --rm -v vcon-etc:/etc/vcon-server -v vcon-data:/var/lib/vcon-server \
  vcon-server:$VERSION check --config /etc/vcon-server/vcon-server.toml
```

```text
vcon-server: memory cannot be locked: Cannot allocate memory (os error 12); allow it, for example LimitMEMLOCK=infinity
```

## With the objects in an S3 bucket

The server in the container can keep its objects in an S3 bucket too. [Keep vCons in an S3
bucket](@/docs/s3-storage.md) sets up the bucket, its key and the configuration. For a container:

- put the secret key file and the storage service's certificate authority
  in the `vcon-etc` volume, owned by `vcon` with mode `0400`, and name them
  in `storage.s3.secret_access_key_file` and `storage.s3.ca_file` by their
  paths in the container, such as `/etc/vcon-server/s3.secret`;
- make sure the container can reach the service's address and port: with
  `objects.example.com` resolved by the host's DNS, or with
  `--add-host objects.example.com:<address>` on each `docker run`;
- run every command the same way: each one, `backup` and `check`
  included, reaches the bucket at start (see the
  [command line](@/docs/command-line.md)).

## When a step fails

- **`memory cannot be locked: Cannot allocate memory (os error 12)`:** the
  container was started without `--ulimit memlock=-1`; see
  [without the memory-lock limit](#without-the-memory-lock-limit). With
  Compose, the service needs the `ulimits` entry of `compose.yaml`.
- **`docker build` stops at `sha256sum`:** the archive downloaded is not
  the one `SHA256SUMS.txt` names. Build again; if it stops again, do not
  use the archive.
- **`docker build` stops at `curl` with `404`:** no release has the version
  in `VERSION`. The
  [releases page](https://github.com/NormB/vcon-server/releases) lists them.
- **`curl: (6) Could not resolve host: vcon.example.com`:** the request was
  made with `curl` and not with `ask`, and the name is not in DNS.
- **`curl: (7) Failed to connect`:** the container is not running, or port
  8443 is not published. `docker ps` lists it with its ports, and
  `docker logs vcon-server` shows why the server stopped.
- **Any other failed request:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).

## Remove everything

This deletes the data and the master key with their volumes. Do it only for
a server you are trying out:

<!-- docs-test: always -->
```sh
docker compose down >/dev/null 2>&1
docker rm -f vcon-server >/dev/null 2>&1
docker volume rm vcon-etc vcon-data vcon-backup >/dev/null
docker image rm ghcr.io/normb/vcon-server:$VERSION >/dev/null 2>&1 || true
docker image rm vcon-server:$VERSION >/dev/null
sudo rm -f /usr/local/share/vcon-server/container-ca.pem
cd .. && rm -r vcon-container
```

## Next

- [Store your first vCon](@/docs/first-vcon.md).
- [Back up and restore](@/docs/backup-and-restore.md): what a restore brings back.
- [Operations](@/docs/operations.md): what to look at once a week.
