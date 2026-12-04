# The perf gate's measurement (ci.yml, "perf gate, counts per operation"):
# valgrind, and what scripts/perf_gate.py measure and scripts/scale-run.sh
# call. The counts depend on valgrind's and the C library's versions, so
# both are fixed here, at image build time, not taken from a mirror on
# every run. Ubuntu 24.04 is the runner's release, so the server built on
# the runner links against the same C library major version.
FROM ubuntu:24.04@sha256:fe81560990fae86dc4743202b2cb4d3df98d0bcf949173cecef15ce1127ef852
RUN apt-get update -qq \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends valgrind python3 jq openssl util-linux >/dev/null \
 && rm -rf /var/lib/apt/lists/* \
 && valgrind --version
