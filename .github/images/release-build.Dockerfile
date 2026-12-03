# The release build container (release.yml, reproducible.yml): AlmaLinux 9,
# glibc 2.34, the floor the release binaries are held to, with git, the C
# toolchain and Perl the vendored OpenSSL and SQLCipher build with
# (perl-core: OpenSSL's Configure needs modules the minimal perl leaves
# out), binutils and Python for scripts/check_glibc.py, diffutils for the
# reproducible check's cmp and diff, and xz. scripts/release-build-env.sh
# adds rustup and the toolchain rust-toolchain.toml names.
FROM almalinux:9@sha256:1dc2f882fd8c5c1eb4747953cf8516e0f36d4d4aeba6a17f97e7b12d495e8547
RUN dnf install -y -q git-core gcc make perl-core binutils diffutils python3 xz \
 && dnf clean all
