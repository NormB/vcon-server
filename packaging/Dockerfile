# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# The image of vcon-server, ghcr.io/normb/vcon-server: the program of the
# release archive on Debian's small base. scripts/server-image.sh builds it for
# linux/amd64 and linux/arm64 from the archives of release.yml, so nothing is
# compiled here, and no step runs a program of the other CPU.
#
# The base has a shell: website/content/docs/container.md makes the master key
# and the configuration in the volumes with it, and the health check uses it.
FROM --platform=$BUILDPLATFORM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS account
# For useradd, which writes the day it ran into /etc/shadow.
ARG SOURCE_DATE_EPOCH
RUN useradd --system --user-group --uid 10001 --no-create-home --home-dir /var/lib/vcon-server \
      --shell /usr/sbin/nologin vcon \
 && mkdir /empty

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
ARG TARGETARCH
COPY --from=account /etc/passwd /etc/group /etc/shadow /etc/gshadow /etc/
COPY --chmod=0755 ${TARGETARCH}/vcon-server /usr/local/bin/vcon-server
COPY --chmod=0644 ${TARGETARCH}/LICENSE-MIT ${TARGETARCH}/LICENSE-APACHE /usr/share/doc/vcon-server/
# A new named volume takes its owner and its mode from these.
COPY --from=account --chown=10001:10001 --chmod=0700 /empty /var/lib/vcon-server
COPY --from=account --chown=10001:10001 --chmod=0700 /empty /etc/vcon-server
COPY --from=account --chown=10001:10001 --chmod=0700 /empty /backup
# By number, so that Kubernetes can see that it is not root.
USER 10001:10001
EXPOSE 8443
# The server listens only once it is ready to answer. GET /health needs a key, and
# an image has none, so this asks whether the port takes a connection.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10m --start-interval=2s \
  CMD ["/bin/bash", "-c", "exec 3<>\"/dev/tcp/127.0.0.1/${VCON_HEALTH_PORT:-8443}\""]
ENTRYPOINT ["vcon-server"]
CMD ["serve", "--config", "/etc/vcon-server/vcon-server.toml"]
