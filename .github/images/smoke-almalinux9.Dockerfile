# The release smoke job on AlmaLinux 9 (release.yml): what the curl client
# needs (scripts/run-clients.sh); the image has curl.
FROM almalinux:9@sha256:1dc2f882fd8c5c1eb4747953cf8516e0f36d4d4aeba6a17f97e7b12d495e8547
RUN dnf install -y -q jq openssl python3 \
 && dnf clean all
