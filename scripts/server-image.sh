#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# The container image of the server (packaging/Dockerfile): builds it for both
# platforms from the archives of a release, tries it, and gives it to a registry.
#
#   scripts/server-image.sh build DIR VERSION OUT
#       makes OUT, an OCI archive for linux/amd64 and linux/arm64, from
#       DIR/vcon-server-VERSION-<target>.tar.gz
#   scripts/server-image.sh load OUT NAME
#       gives Docker the image of this machine's platform as NAME
#   scripts/server-image.sh try NAME VERSION
#       starts it as website/content/docs/container.md does, with less allowed,
#       and stores and reads a vCon
#   scripts/server-image.sh push OUT REPOSITORY
#       uploads it without a tag, and prints its digest
#   scripts/server-image.sh tag REPOSITORY DIGEST VERSION
#       gives it the tag VERSION. A tag that has another image is not changed
#
# Push and tag are two steps, so that a release can do everything that may
# fail before anybody finds the image by its version. `docker login` comes
# first. load, push and tag need skopeo; try needs curl, jq and openssl.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
# v0.35.2
BUILDKIT="moby/buildkit@sha256:806a47f64ca083ba5729962932a9a5221cce2caf09948e20e671161835091f0c"
declare -A TARGETS=([amd64]=x86_64-unknown-linux-gnu [arm64]=aarch64-unknown-linux-gnu)

fail() {
  echo "server-image: $*" >&2
  exit 1
}

# digest_of REFERENCE: the sha256 of the image's index.
digest_of() {
  skopeo inspect --raw "$1" | sha256sum | sed 's/ .*//; s/^/sha256:/'
}

build() {
  local dir version="$2" out arch stage base from word words=()
  dir="$(realpath "$1")"
  out="$(realpath -m "$3")"
  work="$(mktemp -d)"
  builder="vcon-server-image-$$"
  trap 'docker buildx rm --force "$builder" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
  for arch in "${!TARGETS[@]}"; do
    stage="vcon-server-$version-${TARGETS[$arch]}"
    mkdir "$work/$arch"
    tar -xzf "$dir/$stage.tar.gz" -C "$work/$arch" --strip-components=1 \
      "$stage/vcon-server" "$stage/LICENSE-MIT" "$stage/LICENSE-APACHE"
  done
  base="$(sed -n 's/^FROM \(--platform=[^ ]* \)\?\([^ ]*@sha256:[0-9a-f]*\).*/\2/p' "$root/packaging/Dockerfile" | sort -u)"
  [ "$(wc -l <<< "$base")" = 1 ] || fail "packaging/Dockerfile names more than one base"
  from="$("$root/scripts/pull-image.sh" "$base")"
  SOURCE_DATE_EPOCH="$(git -C "$root" log -1 --format=%ct)"
  export SOURCE_DATE_EPOCH
  # The registry shows the words of the index, and Docker those of the image.
  for word in \
    "title=vcon-server" \
    "description=Stores conversations as vCons, encrypted, with retention, holds, erasure and an audit log." \
    "version=$version" \
    "revision=$(git -C "$root" rev-parse HEAD)" \
    "created=$(date -u -d "@$SOURCE_DATE_EPOCH" +%Y-%m-%dT%H:%M:%SZ)" \
    "source=https://github.com/NormB/vcon-server" \
    "url=https://vcon-server.com" \
    "licenses=MIT OR Apache-2.0"; do
    words+=(--label "org.opencontainers.image.$word" --annotation "index:org.opencontainers.image.$word")
  done
  docker buildx create --name "$builder" --driver docker-container \
    --driver-opt "image=$("$root/scripts/pull-image.sh" "$BUILDKIT")" > /dev/null
  docker buildx build --builder "$builder" --file "$root/packaging/Dockerfile" \
    --platform linux/amd64,linux/arm64 --provenance=false --sbom=false \
    --build-context "$base=docker-image://$from" "${words[@]}" \
    --output "type=oci,dest=$out,rewrite-timestamp=true" "$work"
}

# Through a file: skopeo of Ubuntu 24.04 is too old to speak to Docker itself.
load() {
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  skopeo copy --quiet "oci-archive:$1" "docker-archive:$work/image.tar:$2"
  docker load --quiet --input "$work/image.tar"
}

try() {
  local image="$1" version="$2" port key body answer tenant
  # Not local: the trap runs after this function.
  id="vcon-server-image-$$"
  work="$(mktemp -d)"
  trap 'docker rm --force "$id" >/dev/null 2>&1 || true
    docker volume rm --force "$id-etc" "$id-data" >/dev/null 2>&1 || true
    rm -rf "$work"' EXIT
  # With less than Docker allows by default: the image must not need more.
  local run=(--ulimit memlock=-1 --read-only --cap-drop ALL --security-opt no-new-privileges
    --volume "$id-etc:/etc/vcon-server" --volume "$id-data:/var/lib/vcon-server")
  local config=(--config /etc/vcon-server/vcon-server.toml)
  vcs() { docker run --rm --interactive "${run[@]}" "$@"; }

  [ "$(docker run --rm --ulimit memlock=-1 "$image" -V)" = "vcon-server $version" ] \
    || fail "it is not version $version"
  [ "$(docker image inspect "$image" --format '{{.Config.User}}')" = 10001:10001 ] || fail "it does not run as 10001"
  # The volumes are new: their owner and mode are the image's.
  answer="$(vcs --entrypoint sh "$image" -c 'id -un; stat -c "%U %a" /etc/vcon-server /var/lib/vcon-server /backup')"
  [ "$answer" = $'vcon\nvcon 700\nvcon 700\nvcon 700' ] || fail "the account or its directories: $answer"

  vcs --entrypoint sh "$image" -c \
    'head -c 32 /dev/urandom > /etc/vcon-server/master.key && chmod 0400 /etc/vcon-server/master.key'
  vcs "$image" cert create --name localhost --dir /etc/vcon-server > /dev/null
  vcs --entrypoint cat "$image" /etc/vcon-server/ca.pem > "$work/ca.pem"
  vcs --entrypoint sh "$image" -c 'cat > /etc/vcon-server/vcon-server.toml' <<'TOML'
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"
TOML
  tenant="$(vcs "$image" tenant create image "${config[@]}" | jq -r .id)"
  key="$(vcs "$image" key create --tenant "$tenant" --scope write --scope read --label image "${config[@]}" | jq -r .token)"

  docker run --detach --name "$id" "${run[@]}" --publish 127.0.0.1::8443 "$image" > /dev/null
  healthy "$id"
  port="$(docker port "$id" 8443/tcp | sed 's/.*://')"
  body='{"vcon":"0.5.0","uuid":"01a2b7e8-bb00-83a7-bb82-041452eb905f","created_at":"2026-12-27T14:30:12Z","parties":[{"tel":"+15555550101"}]}'
  ask() {
    curl --silent --show-error --fail-with-body --cacert "$work/ca.pem" \
      --header "Authorization: Bearer $key" "$@"
  }
  ask --header "Content-Type: application/vcon" --data-binary "$body" "https://localhost:$port/vcons" > /dev/null
  # Once more after a stop and a start: it is in the volume, not in the container.
  docker stop "$id" > /dev/null
  [ "$(docker inspect "$id" --format '{{.State.ExitCode}}')" = 0 ] || fail "it did not stop by itself"
  docker start "$id" > /dev/null
  healthy "$id"
  port="$(docker port "$id" 8443/tcp | sed 's/.*://')"
  [ "$(ask "https://localhost:$port/vcons/01a2b7e8-bb00-83a7-bb82-041452eb905f")" = "$body" ] \
    || fail "the vCon came back changed"
  # The health check must be able to fail.
  docker stop "$id" > /dev/null
  if docker run --rm --entrypoint /bin/bash "$image" -c "$(docker image inspect "$image" --format '{{index .Config.Healthcheck.Test 3}}')" 2> /dev/null; then
    fail "the health check passes where no server runs"
  fi
  echo "server-image: $image ($(docker image inspect "$image" --format '{{.Os}}/{{.Architecture}}')): ok"
}

# healthy NAME: waits for the image's own health check.
healthy() {
  local state
  for _ in $(seq 60); do
    state="$(docker inspect "$1" --format '{{.State.Status}} {{.State.Health.Status}}')"
    [ "$state" != "running healthy" ] || return 0
    [[ "$state" == running* ]] || break
    sleep 1
  done
  docker logs "$1" >&2
  fail "it is '$state', not healthy"
}

tag() {
  local repository="$1" digest="$2" version="$3" theirs
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  if skopeo inspect --raw "docker://$repository:$version" > "$work/manifest" 2> "$work/error"; then
    theirs="sha256:$(sha256sum < "$work/manifest" | cut -d' ' -f1)"
    [ "$theirs" = "$digest" ] || fail "$repository:$version is $theirs already, not $digest"
  elif grep -qi 'manifest unknown' "$work/error"; then
    "$root/scripts/retry.sh" skopeo copy --quiet --all --preserve-digests \
      "docker://$repository@$digest" "docker://$repository:$version" >&2
  else
    # A registry that is down says nothing about the tag.
    cat "$work/error" >&2
    exit 1
  fi
}

case "${1:-} $#" in
  "build 4") build "$2" "$3" "$4" ;;
  "load 3") load "$2" "$3" ;;
  "try 3") try "$2" "$3" ;;
  "push 3")
    digest="$(digest_of "oci-archive:$2")"
    "$root/scripts/retry.sh" skopeo copy --quiet --all --preserve-digests "oci-archive:$2" "docker://$3@$digest" >&2
    echo "$digest"
    ;;
  "tag 4") tag "$2" "$3" "$4" ;;
  *) sed -n '5,23s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
