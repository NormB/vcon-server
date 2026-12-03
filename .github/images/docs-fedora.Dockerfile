# The Fedora image of the foreground-fedora how-to scenario
# (scripts/docs_test.py, Scenario.image): the packages getting-started.md
# installs, and script(1) for the runner's terminal steps, then no package
# repository. A page's `dnf install` finds each package already installed,
# with no network; one this file leaves out fails with "No match for
# argument". The install paths (install.md) run on fedora:44 itself.
FROM fedora:44@sha256:15da97ed9aa94dd3d92c3925eb89520f6c80e07ea7ee24cba848d1f8b6912b3e
RUN dnf install -y -q sudo curl openssl jq procps-ng diffutils util-linux-script \
 && dnf clean all \
 && rm -f /etc/yum.repos.d/*.repo
