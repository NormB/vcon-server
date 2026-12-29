+++
title = "Install"
description = "Put the vcon-server program on a Linux machine: download the release and check it, in five commands. Below are the other ways: with cargo, from source, in a container, or the client alone."
weight = 10

[extra]
group = "start"
recording_law = true
+++

A [vCon](@/docs/what-a-vcon-is.md) is one file that holds one conversation: a call, a chat or
a message. vcon-server keeps such files encrypted, and gives them only to those who have a key.
It does not record calls itself. Other programs send it their vCons.

This page puts the program at `/usr/local/bin/vcon-server`. Nothing else has to be installed
around it. [Getting started](@/docs/getting-started.md) then sets it up and starts it.

Most people take the release, which is ready to run. For Docker, a build of your own, or
the client program alone, see [other ways to install](#other-ways-to-install).

## What the host needs

- **Linux on x86_64 or aarch64**. No other system is built or tested.
- **glibc 2.34 or later**, for the release. That is Debian 12, Ubuntu 22.04, AlmaLinux 9,
  Fedora 44, and anything newer. The last number of this line is yours:

  ```sh
  ldd --version | sed -n 1p
  ```

  ```text
  ldd (<distribution>) <glibc version>
  ```

  On an older system, [install with cargo](#install-with-cargo).
- **An account with `sudo`.** The commands run as an ordinary user. For those that say "as
  root", open a root shell with `sudo -i`, or with `su -` if there is no `sudo` yet. Leave it
  with `exit` before you go on.
- **One shell and one folder** for the whole page. Later steps use what earlier steps set and
  saved.

## Download a release

### What to install first

A small Debian or Ubuntu image lacks some of these tools. As root:

<!-- docs-test: only apt release -->
```sh
apt-get update -qq
apt-get install -y -qq sudo curl ca-certificates tar gzip >/dev/null
```

On Fedora, as root:

<!-- docs-test: only dnf release -->
```sh
dnf install -y -q sudo curl tar gzip
```

### Download and check it

<!-- docs-test: only release -->
```sh
VERSION=0.7.6
ARCHIVE=vcon-server-$VERSION-$(uname -m)-unknown-linux-gnu.tar.gz
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/$ARCHIVE
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/SHA256SUMS.txt
sha256sum -c SHA256SUMS.txt --ignore-missing
```

```text
vcon-server-<version>-<cpu>-unknown-linux-gnu.tar.gz: OK
```

`OK` means that the archive arrived whole. Stop if it says `FAILED`: see
[when a step fails](#when-a-step-fails).

Unpack it, and look inside:

<!-- docs-test: only release -->
```sh
tar -xzf "$ARCHIVE"
ls "${ARCHIVE%.tar.gz}"
```

```text
LICENSE-APACHE
LICENSE-MIT
README.md
vcon-server
```

Install the program:

<!-- docs-test: only release -->
```sh
sudo install -m 0755 "${ARCHIVE%.tar.gz}/vcon-server" /usr/local/bin/vcon-server
vcon-server -V
```

```text
vcon-server <version>
```

**It is installed.** Go on with [getting started](@/docs/getting-started.md). The next two
parts are further checks, for those who want proof of where the program comes from.

### Check the signed checksums

The check above shows that the archive fits `SHA256SUMS.txt`. This one shows that
`SHA256SUMS.txt` itself is the one of this project: each release signs it, and
[cosign](https://docs.sigstore.dev/cosign/system_config/installation/) checks the
signature. Install cosign. On Debian 13:

<!-- docs-test: only debian release -->
```sh
sudo apt-get install -y -qq cosign >/dev/null
```

Ubuntu 24.04 and Fedora 44 have no package of it, so take the one that cosign itself
publishes. On Ubuntu:

<!-- docs-test: only ubuntu release -->
```sh
COSIGN_DEB=cosign_3.0.6_$(dpkg --print-architecture).deb
curl -fsSLO https://github.com/sigstore/cosign/releases/download/v3.0.6/$COSIGN_DEB
sudo apt-get install -y -qq "./$COSIGN_DEB" >/dev/null
```

On Fedora:

<!-- docs-test: only dnf release -->
```sh
sudo dnf install -y -q https://github.com/sigstore/cosign/releases/download/v3.0.6/cosign-3.0.6-1.$(uname -m).rpm
```

Then check:

<!-- docs-test: only release -->
```sh
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/SHA256SUMS.txt.sigstore.json
cosign verify-blob SHA256SUMS.txt \
  --bundle SHA256SUMS.txt.sigstore.json \
  --certificate-identity-regexp '^https://github\.com/NormB/vcon-server/\.github/workflows/release\.yml@refs/tags/v' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

```text
Verified OK
```

The two long options say who must have signed: the release workflow of this repository, run
for a version tag.

### Check where it was built

GitHub keeps a signed record for each file of a release: which workflow built it, and from
which commit. To check it you need the [GitHub CLI](https://cli.github.com/), `gh`, signed in
with `gh auth login` or with a token in `GH_TOKEN`. The `gh` that Debian 13 and Ubuntu 24.04
have is too old, so take it from GitHub:

<!-- docs-test: only apt release -->
```sh
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg \
  | sudo tee /etc/apt/keyrings/githubcli-archive-keyring.gpg >/dev/null
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main" \
  | sudo tee /etc/apt/sources.list.d/github-cli.list >/dev/null
sudo apt-get update -qq
sudo apt-get install -y -qq gh >/dev/null
```

On Fedora:

<!-- docs-test: only dnf release -->
```sh
sudo dnf install -y -q gh
```

Check that this `gh` has the command:

<!-- docs-test: only release -->
```sh
gh attestation --help | sed -n 1p
```

```text
Download and verify artifact attestations.
```

Check the archive:

<!-- docs-test: only release -->
```sh
gh attestation verify "$ARCHIVE" --repo NormB/vcon-server --signer-workflow NormB/vcon-server/.github/workflows/release.yml >/dev/null && echo verified
```

```text
verified
```

Without `>/dev/null` it also prints the workflow and the commit. To see what a changed file
looks like, change one:

<!-- docs-test: only release -->
```sh
cp "$ARCHIVE" changed.tar.gz && printf x >> changed.tar.gz
```

<!-- docs-test: only release; exit 1 -->
```sh
gh attestation verify changed.tar.gz --repo NormB/vcon-server
```

```text
Error: HTTP 404: Not Found (<url of the changed file's attestations>)
```

<!-- docs-test: only release -->
```sh
rm changed.tar.gz
```

This record says who built a file, and not that it is a release: builds of `main` have
one too. The signed checksums say that it is the release.

### What a release holds

Each [release on GitHub](https://github.com/NormB/vcon-server/releases) has these files:

| File | What it is |
|---|---|
| `vcon-server-<version>-<cpu>-unknown-linux-gnu.tar.gz` | The server, for `x86_64` and `aarch64`. SQLCipher and OpenSSL are compiled in, from their packages on crates.io |
| `vcon-client-<version>-…`, `vcon-client_<version>-1_….deb` | [The client program](@/docs/vcon-client.md), since 0.7.2 |
| `libvcon…` | [The library for C](@/docs/libvcon.md), since 0.7.0 |
| `SHA256SUMS.txt`, `SHA256SUMS.txt.sigstore.json` | The checksum of each file, and the signature over them |
| `….cdx.json` | For each program, the list of everything that is compiled into it (an SBOM, in the CycloneDX format) |
| `vcon-server-<version>.intoto.jsonl` | The record of where the files were built, as a file. [SECURITY.md](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#verifying-a-release) shows how to check it |

### When a step fails

| What you see | What to do |
|---|---|
| `curl: (22) The requested URL returned error: 404` | This is a new shell without the variables: set `VERSION` and `ARCHIVE` again, as in [download and check it](#download-and-check-it). Or there is no such version: the [releases page](https://github.com/NormB/vcon-server/releases) lists every one |
| `sha256sum: WARNING: 1 computed checksum did NOT match` | The download is damaged, or it is not the released file. Delete it and download it again. If it fails again, do not run it, and [report it](@/docs/security.md#reporting-a-vulnerability) |
| `sha256sum: SHA256SUMS.txt: no file was verified` | The archive is not in this folder, or has another name |
| ``version `GLIBC_2.34' not found`` | The system is too old for the release. [Install with cargo](#install-with-cargo) |
| `To get started with GitHub CLI, please run:  gh auth login` | `gh` is not signed in. Do so, or set `GH_TOKEN` |
| `unknown command "attestation" for "gh"` | This `gh` is too old. Install it from GitHub, as shown above |
| `tuf refresh failed`, with `x509: certificate signed by unknown authority` | The CA certificates are missing. Install `ca-certificates` |
| `no matching CertificateIdentity found` | This project's release workflow did not make the signature. Do not run the program, and [report it](@/docs/security.md#reporting-a-vulnerability) |
| `invalid signature when validating ASN.1 encoded signature` | `SHA256SUMS.txt` is not the file that was signed. Download it again. If it fails again, report it |

## Other ways to install

| You want | Go to |
|---|---|
| The server in Docker | [Run it in a container](@/docs/container.md) |
| The client program alone, on another machine | [Install the client](#install-the-client) |
| To run it on an older system | [Install with cargo](#install-with-cargo) |
| The newest code, or a build you have changed | [Build from source](#build-from-source) |
| A newer version in place of the one you have | [Upgrade](@/docs/upgrading.md) |

## Install the client

[`vcon-client`](@/docs/vcon-client.md), since 0.7.2, stores and reads vCons from another
machine. It needs glibc 2.34 or later and nothing else. Set `VERSION` and get
`SHA256SUMS.txt` as in [download and check it](#download-and-check-it). Then, on Debian 12 or
Ubuntu 22.04 or later:

<!-- docs-test: only apt release -->
```sh
DEB=vcon-client_$VERSION-1_$(dpkg --print-architecture).deb
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/$DEB
sha256sum -c SHA256SUMS.txt --ignore-missing
sudo apt-get install -y -qq "./$DEB" >/dev/null
vcon-client --version
```

```text
…
vcon-client <version>
```

On another system:

<!-- docs-test: only release -->
```sh
CLIENT=vcon-client-$VERSION-$(uname -m)-unknown-linux-gnu
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/$CLIENT.tar.gz
sha256sum -c SHA256SUMS.txt --ignore-missing
tar -xzf "$CLIENT.tar.gz"
sudo install -m 0755 "$CLIENT/vcon-client" /usr/local/bin/vcon-client
vcon-client --version
```

```text
…
vcon-client <version>
```

## Install with cargo

`cargo`, the tool of the Rust language, builds the server from its package on
[crates.io](https://crates.io/crates/vcon-server). The result fits the system that builds
it, so it also runs where the release does not. It takes several minutes, and it needs Rust
1.99 or later, a C compiler, `make` and `perl`.

### What to install first

On Debian or Ubuntu, as root:

<!-- docs-test: only apt cargo -->
```sh
apt-get update -qq
apt-get install -y -qq sudo curl ca-certificates gcc libc6-dev make perl >/dev/null
```

On Fedora, as root:

<!-- docs-test: only dnf cargo -->
```sh
dnf install -y -q sudo curl gcc make perl
```

The Rust of Debian 13 and Ubuntu 24.04 is too old. Install it with
[rustup](https://rustup.rs/), as the user who builds:

<!-- docs-test: only cargo -->
```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
. "$HOME/.cargo/env"
cargo --version
```

```text
…
cargo <version>
```

### Build and install it

<!-- docs-test: only cargo -->
```sh
cargo install vcon-server --locked
```

`--locked` takes the exact versions of all parts that the release was tested with.

The release binaries have two features more, the `postgres` and `fleet` cargo features:
the [catalogs in PostgreSQL](@/docs/postgres-catalog.md), a preview with
[limits](@/docs/postgres-catalog.md#the-limits-of-the-preview), and
[reading several servers](@/docs/fleet.md). If you want them, run this in place of the
command above:
`cargo install vcon-server --locked --features postgres,fleet`

Near the end it prints:

```text
…
   Installed package `vcon-server v<version>` (executable `vcon-server`)
…
```

Put it where the other pages expect it:

<!-- docs-test: only cargo -->
```sh
sudo install -m 0755 "$HOME/.cargo/bin/vcon-server" /usr/local/bin/vcon-server
vcon-server -V
```

```text
vcon-server <version>
```

### When a step fails

- **``error: linker `cc` not found``:** there is no C compiler. Install the packages above.
- **`it requires rustc 1.99 or newer, while the currently active rustc version is`:** the
  Rust of the system comes first in `PATH`. Run `. "$HOME/.cargo/env"` and try again.

To build it with the system's OpenSSL, see
[build it on OpenSSL](@/docs/cryptography.md#build-it-on-openssl).

## Build from source

This builds the newest code of the repository, which can be ahead of the latest release. It
needs what [cargo](#install-with-cargo) needs, and `git`.

### What to install first

On Debian or Ubuntu, as root:

<!-- docs-test: only apt source -->
```sh
apt-get update -qq
apt-get install -y -qq sudo curl ca-certificates git gcc libc6-dev make perl >/dev/null
```

On Fedora, as root:

<!-- docs-test: only dnf source -->
```sh
dnf install -y -q sudo curl git gcc make perl
```

Then install rustup. At the first build it fetches the exact Rust version that the
repository names:

<!-- docs-test: only source -->
```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
. "$HOME/.cargo/env"
```

### Build and install it

<!-- docs-test: only source -->
```sh
git clone -q https://github.com/NormB/vcon-server.git
cd vcon-server
cargo build --release --locked -p vcon-server
./target/release/vcon-server -V
```

```text
…
vcon-server <version>
```

For the two features that the release has in addition, build with
`cargo build --release --locked -p vcon-server --features postgres,fleet`
in place of the third line. Then install it:

<!-- docs-test: only source -->
```sh
sudo install -m 0755 target/release/vcon-server /usr/local/bin/vcon-server
vcon-server -V
```

```text
vcon-server <version>
```

### Building without network access

The build fetches all parts from crates.io and from nowhere else. To build on a machine
without network, fetch them once while you are online:

<!-- docs-test: skip the runner does not build offline -->
```sh
mkdir -p .cargo && cargo vendor >> .cargo/config.toml
cargo build --release --offline
```

### When a step fails

What is said for [cargo](#install-with-cargo) holds here too. `git: command not found` means
that `git` is missing: install it as shown above.

## Next

[Getting started](@/docs/getting-started.md): set the server up and start it.

CI runs the commands of this page every night in fresh Debian 13, Ubuntu 24.04 and Fedora 44
containers, but for the build without network.
