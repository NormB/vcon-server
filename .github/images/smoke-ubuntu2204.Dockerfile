# The release smoke job on Ubuntu 22.04 (release.yml): what the curl client
# needs (scripts/run-clients.sh).
FROM ubuntu:22.04@sha256:e0f80c829509ef4df9e76bd8944eb7b8ec25cbb379b112a7f9448b2c77a77c9b
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends curl jq openssl python3 ca-certificates >/dev/null \
 && rm -rf /var/lib/apt/lists/*
