#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# pull-image.sh <repository>[:<tag>]@sha256:<digest>: pulls the image from
# the first source that gives it and prints the reference to run it by,
# <source>@sha256:<digest>, as the only line on stdout:
#
#   image="$(scripts/pull-image.sh "$IMAGE")"
#   docker run "$image" ...
#
# scripts/image-sources.txt names the sources of each repository; one that
# is not in it has one source, itself. Every source is asked for the digest
# of the pin, so docker refuses other bytes. An image that is here already,
# from any of them, is not pulled again.
#
# Public registries limit how much an address may pull, and the addresses of
# GitHub's runners are shared: on 2026-12-24 Docker Hub, then
# public.ecr.aws, refused CI images that other registries had. So each round
# asks every source once. PULL_DELAYS holds the seconds before each further
# round (default: 255 s in all, as scripts/fetch-pinned.sh waits), and
# PULL_TIMEOUT the seconds one pull may take (default 600).
#
# A job's `container:` and `services:` images are pulled by the runner
# before the first step, from one source; so a job runs an image of another
# owner in a step, through this script (scripts/test_pull_image.py).
#
# Exit 1: no source gave the image. Exit 2: the argument is not a pin.
set -euo pipefail
if [ $# -ne 1 ] || ! [[ "$1" =~ ^([^@[:space:]]+)@(sha256:[0-9a-f]{64})$ ]]; then
  echo "usage: pull-image.sh <repository>[:<tag>]@sha256:<digest>" >&2
  exit 2
fi
repository="${BASH_REMATCH[1]}"
digest="${BASH_REMATCH[2]}"
# A colon after the last slash starts a tag; one before it, a port.
case "${repository##*/}" in *:*) repository="${repository%:*}" ;; esac
read -ra delays <<< "${PULL_DELAYS-5 10 20 40 60 60 60}"
limit="${PULL_TIMEOUT:-600}"

row="$(awk -v name="$repository" '$1 == name { $1 = ""; print; exit }' "$(dirname "$0")/image-sources.txt")"
read -ra sources <<< "$row"
[ "${#sources[@]}" -gt 0 ] || sources=("$repository")

for source in "${sources[@]}"; do
  if docker image inspect "$source@$digest" > /dev/null 2>&1; then
    echo "$source@$digest"
    exit 0
  fi
done
for ((round = 0; ; round++)); do
  for source in "${sources[@]}"; do
    if timeout "$limit" docker pull --quiet "$source@$digest" > /dev/null; then
      echo "pull-image: $repository from $source" >&2
      echo "$source@$digest"
      exit 0
    fi
    echo "pull-image: $source did not give $digest" >&2
  done
  [ "$round" -lt "${#delays[@]}" ] || break
  echo "pull-image: every source again in ${delays[round]} s" >&2
  sleep "${delays[round]}"
done
echo "pull-image: $repository@$digest could not be pulled in $((round + 1)) rounds from: ${sources[*]}" >&2
exit 1
