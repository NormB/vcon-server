# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Data written by a vcon-server on one cryptographic library, read by one on
another, both ways.

    python3 -I scripts/cross_library.py ONE OTHER

ONE and OTHER are vcon-server programs. For each of the two orders, the first
makes a data directory, a tenant, a key and VCONS vCons. The second reads
each byte-equal, stores as many more, and wraps every key anew (`rekey
tenant`, `rekey master`). The first then reads all of them byte-equal. After
each step the program that did not write runs `check`, which opens every
sealed object and catalog and checks the audit logs' signed checkpoints, and
`audit verify`. So sealed objects, wrapped keys, SQLCipher catalogs, derived
keys, token hashes, hash trees and checkpoint signatures cross.

Last, the second seals a backup to two custodians, one key made by each
program, and the first verifies it, restores it with either key and checks
what it restored. So the seal's key agreement, key derivation, encryption and
signature cross too.

Needs openssl(1) for a certificate and a memory lock limit that lets the
server start. Exits 1 naming the step that failed.
"""

import json
import os
import pathlib
import socket
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

VCONS = 12
# Seconds for a command, and for the server to answer after its start.
DEADLINE = 120


class Failed(Exception):
    """A step failed; the message says which."""


def vcon(n):
    """The uuid and the bytes of the nth vCon; its body grows with n."""
    uuid = f"01a07da8-c2bb-83e5-b9a2-{n:012x}"
    text = {"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0, "mediatype": "text/plain", "body": "x" * (n * 997), "encoding": "none"}
    whole = {
        "vcon": "0.4.0",
        "uuid": uuid,
        "created_at": "2026-10-23T12:00:00Z",
        "subject": f"call {n}",
        "parties": [{"tel": "+15555550100"}],
        "dialog": [text],
        "analysis": [],
        "attachments": [],
    }
    return uuid, json.dumps(whole).encode()


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Site:
    """One data directory, and the programs run on it."""

    def __init__(self, root):
        self.root = root
        self.port = free_port()
        self.token = ""
        (root / "data").mkdir(mode=0o700)
        self.new_key("master.key")
        made = ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2"]
        made += ["-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1", "-keyout", str(root / "key.pem"), "-out", str(root / "cert.pem")]
        subprocess.run(made, check=True, capture_output=True, timeout=DEADLINE)
        os.chmod(root / "key.pem", 0o600)
        self.config = root / "vcon-server.toml"
        self.config.write_text(
            f'listen = "127.0.0.1:{self.port}"\ndata_dir = "{root}/data"\nmaster_key = "{root}/master.key"\n\n'
            f'[tls]\ncert = "{root}/cert.pem"\nkey = "{root}/key.pem"\n',
            encoding="utf-8",
        )

    def new_key(self, name):
        path = self.root / name
        path.write_bytes(os.urandom(32))
        path.chmod(0o600)
        return path

    def command(self, program, *arguments):
        """Runs a command on the data and answers its last line as JSON."""
        return self.run(program, *arguments, "--config", str(self.config))

    def run(self, program, *arguments):
        """Runs a command and answers its last line as JSON."""
        out = subprocess.run([program, *arguments], capture_output=True, text=True, timeout=DEADLINE, check=False)
        if out.returncode:
            raise Failed(f"{program} {' '.join(arguments)}: exit {out.returncode}: {out.stdout}{out.stderr}")
        lines = out.stdout.strip().splitlines()
        return json.loads(lines[-1]) if lines else None

    def ask(self, method, path, body=None):
        trust = ssl.create_default_context(cafile=str(self.root / "cert.pem"))
        headers = {"Authorization": f"Bearer {self.token}", "Content-Type": "application/json"}
        request = urllib.request.Request(f"https://127.0.0.1:{self.port}{path}", data=body, method=method, headers=headers)
        try:
            with urllib.request.urlopen(request, context=trust, timeout=DEADLINE) as answer:
                return answer.read()
        except urllib.error.HTTPError as e:
            raise Failed(f"{method} {path}: {e.code} {e.read()[:300]!r}") from None

    def served_by(self, program, work):
        """Runs `work` while `program` serves the data."""
        with open(self.root / "serve.log", "w+", encoding="utf-8") as log:
            server = subprocess.Popen([program, "serve", "--config", str(self.config)], stdout=subprocess.DEVNULL, stderr=log)
            try:
                until = time.monotonic() + DEADLINE
                while True:
                    try:
                        self.ask("GET", "/health")
                        break
                    except (urllib.error.URLError, ConnectionError):
                        if server.poll() is not None or time.monotonic() > until:
                            log.seek(0)
                            raise Failed(f"{program} serve does not answer: {log.read()[-2000:]}") from None
                        time.sleep(0.05)
                work()
            finally:
                server.terminate()
                server.wait(DEADLINE)

    def store(self, numbers):
        for uuid, body in map(vcon, numbers):
            self.ask("POST", "/vcons", body)

    def read(self, numbers):
        for uuid, body in map(vcon, numbers):
            if self.ask("GET", f"/vcons/{uuid}") != body:
                raise Failed(f"{uuid} reads back other bytes")

    def judged_by(self, program, tenant):
        found = self.command(program, "check")
        if found["problems"]:
            raise Failed(f"{program} check: {found}")
        self.command(program, "audit", "verify", "--tenant", tenant)
        self.command(program, "audit", "verify", "--admin")


def sealed(sealing, opening, site):
    """A backup `sealing` seals, verified, restored and checked by `opening`."""
    path = {name: str(site.root / name) for name in ("own.key", "their.key", "server.key", "backup.sealed")}
    ids = {}
    for name, program in (("own.key", opening), ("their.key", sealing)):
        ids[name] = site.run(program, "backup", "keygen", "--out", path[name], "--no-passphrase")["id"]
    site.run(sealing, "backup", "keygen", "--out", path["server.key"], "--signing")
    recipients = ", ".join(f'{{ file = "{path[name]}.pub", id = "{known}" }}' for name, known in ids.items())
    with open(site.config, "a", encoding="utf-8") as config:
        config.write(f'\n[backup]\nsigning_key = "{path["server.key"]}"\nrecipients = [{recipients}]\n')
    site.command(sealing, "backup", path["backup.sealed"])
    signer = ("--signer", path["server.key"] + ".pub")
    site.run(opening, "backup", "verify", path["backup.sealed"], *signer)
    for name in ids:
        restored = str(site.root / f"restored-{name}")
        site.run(opening, "restore", path["backup.sealed"], restored, "--key", path[name], *signer)
        found = site.command(opening, "check", "--restored", restored)
        if found["problems"]:
            raise Failed(f"{opening} check --restored: {found}")


def crossed(first, second, root):
    """Takes data from `first` to `second` and back."""
    site = Site(root)
    tenant = site.command(first, "tenant", "create", "acme")["id"]
    site.token = site.command(first, "key", "create", "--tenant", tenant, "--scope", "write", "--scope", "read", "--label", "k")["token"]
    early, late = range(VCONS), range(VCONS, 2 * VCONS)
    site.served_by(first, lambda: site.store(early))
    site.judged_by(second, tenant)
    site.served_by(second, lambda: (site.read(early), site.store(late)))
    site.command(second, "rekey", "tenant", tenant)
    new = site.new_key("new.key")
    site.command(second, "rekey", "master", "--new-master", str(new))
    new.replace(root / "master.key")
    site.judged_by(first, tenant)
    site.served_by(first, lambda: site.read([*early, *late]))
    sealed(second, first, site)


def main(arguments):
    if len(arguments) != 2:
        print("usage: cross_library.py ONE OTHER", file=sys.stderr)
        return 2
    one, other = (str(pathlib.Path(a).resolve()) for a in arguments)
    for first, second in ((one, other), (other, one)):
        with tempfile.TemporaryDirectory() as root:
            try:
                crossed(first, second, pathlib.Path(root))
            except Failed as why:
                print(f"cross_library: {first}, then {second}: {why}", file=sys.stderr)
                return 1
        print(f"cross_library: ok: written by {pathlib.Path(first).name}, read, extended, rekeyed and sealed by {pathlib.Path(second).name}, read and opened again")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
