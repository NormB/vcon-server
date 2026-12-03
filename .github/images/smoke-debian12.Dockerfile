# The release smoke job on Debian 12 (release.yml): what the curl client
# needs (scripts/run-clients.sh).
FROM debian:12@sha256:854dd8ab51d62866dbd8f5431d15ce77b12983a2a4a1e1fe43a2395dc7ef9f61
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends curl jq openssl python3 ca-certificates >/dev/null \
 && rm -rf /var/lib/apt/lists/*
