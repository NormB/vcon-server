#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Opens a sealed backup without vcon-server.

A second reader of the format, written from its page
(website/content/docs/sealed-backup-format.md) and sharing no code with the
server, so that a backup can be opened by another program and the page is
known to be enough to write one. It makes every check of the page in the
page's order. It needs Python 3.11 or later and the package `cryptography`
(scripts/jose-requirements.txt has the version CI uses); ML-KEM's
decryption is written out here after FIPS 203, since that package takes no
private key in the form the key files hold.

It is slow, keeps the private key in ordinary memory and does not lock it:
for a real restore use `vcon-server restore`.

Usage:
  read_sealed_backup.py BACKUP --key FILE --signer FILE [--to DIRECTORY]
                        [--passphrase-file FILE] [--vectors FILE]
"""

import argparse
import base64
import hashlib
import hmac
import json
import pathlib
import re
import sys

sys.dont_write_bytecode = True

CHUNK = 1 << 20
SIGNATURE = 4627
RECIPIENT = 48 + 1568 + 97 + 12 + 32 + 16
PATH = re.compile(rb"[A-Za-z0-9._-]{1,255}(/[A-Za-z0-9._-]{1,255})*")
HEX16, HEX48 = re.compile(r"[0-9a-f]{32}"), re.compile(r"[0-9a-f]{96}")
TIME = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ")


class Refused(Exception):
    """The backup is not taken, and why."""


def need(holds, why):
    """Refuses the backup unless `holds`."""
    if not holds:
        raise Refused(why)


def label(purpose):
    """L(purpose) of the page."""
    return b"vcon-server sealed-backup/1 " + purpose + b"\0"


def sha384(*parts):
    """H of the parts, joined."""
    return hashlib.sha384(b"".join(parts)).digest()


def mac(key, *parts):
    """HMAC-SHA-384 of the parts, joined."""
    return hmac.new(key, b"".join(parts), hashlib.sha384).digest()


def u(number, size):
    """`number` as `size` big-endian bytes."""
    return number.to_bytes(size, "big")


# ML-KEM-1024 decapsulation, FIPS 203: algorithms 5, 9 to 12, 15 and 18.
# Algorithm 18's re-encryption is left out: with it, any change of the
# ciphertext gives another secret; here a small one may give the same. This
# reader refuses it all the same, since FixedInfo holds the ciphertext and
# the header's signature covers it. Do not use this function elsewhere.
Q, K = 3329, 4


def _bit_reversed(n):
    return int(f"{n:07b}"[::-1], 2)


ZETAS = [pow(17, _bit_reversed(n), Q) for n in range(128)]
GAMMAS = [pow(17, 2 * _bit_reversed(n) + 1, Q) for n in range(128)]


def _decode(bits, data):
    whole = int.from_bytes(data, "little")
    mask = (1 << bits) - 1
    return [(whole >> (bits * n)) & mask for n in range(256)]


def _decompress(bits, values):
    return [(v * Q + (1 << (bits - 1))) >> bits for v in values]


def _ntt(f):
    f, k, length = f[:], 1, 128
    while length >= 2:
        for start in range(0, 256, 2 * length):
            for j in range(start, start + length):
                t = ZETAS[k] * f[j + length] % Q
                f[j + length], f[j] = (f[j] - t) % Q, (f[j] + t) % Q
            k += 1
        length //= 2
    return f


def _from_ntt(f):
    f, k, length = f[:], 127, 2
    while length <= 128:
        for start in range(0, 256, 2 * length):
            for j in range(start, start + length):
                t = f[j]
                f[j] = (t + f[j + length]) % Q
                f[j + length] = ZETAS[k] * (f[j + length] - t) % Q
            k -= 1
        length *= 2
    return [v * 3303 % Q for v in f]


def _multiplied(a, b):
    out = []
    for n in range(128):
        a0, a1, b0, b1 = a[2 * n], a[2 * n + 1], b[2 * n], b[2 * n + 1]
        out += [(a0 * b0 + a1 * b1 * GAMMAS[n]) % Q, (a0 * b1 + a1 * b0) % Q]
    return out


def ml_kem_1024(private, sent):
    """The shared secret `sent` was made with, for its own private key."""
    c1, c2 = sent[: 352 * K], sent[352 * K :]
    total = [0] * 256
    for n in range(K):
        part = _ntt(_decompress(11, _decode(11, c1[352 * n : 352 * (n + 1)])))
        secret = _decode(12, private[384 * n : 384 * (n + 1)])
        total = [(a + b) % Q for a, b in zip(total, _multiplied(secret, part))]
    v = _decompress(5, _decode(5, c2))
    message = 0
    for n, (a, b) in enumerate(zip(v, _from_ntt(total))):
        message |= ((((a - b) % Q) * 2 + Q // 2) // Q & 1) << n
    return hashlib.sha3_512(message.to_bytes(32, "little") + private[3104:3136]).digest()[:32]


def opened(key, nonce, aad, sealed, why):
    """AES-256-GCM's plaintext, or the refusal `why`."""
    from cryptography.exceptions import InvalidTag
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM

    try:
        return AESGCM(key).decrypt(nonce, sealed, aad)
    except InvalidTag as error:
        raise Refused(why) from error


def signed_by(public, message, signature, what):
    """Refuses a signature that is not `public`'s over `message`."""
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.asymmetric.mldsa import MLDSA87PublicKey

    try:
        MLDSA87PublicKey.from_public_bytes(public).verify(signature, message)
    except InvalidSignature as error:
        raise Refused(f"the {what}'s signature is wrong") from error


def unique(pairs):
    """A JSON object with no member twice."""
    members = dict(pairs)
    need(len(members) == len(pairs), "a JSON member is there twice")
    return members


def parsed(data, form, members):
    """The JSON object `data` of the format `form` with just `members`."""
    try:
        value = json.loads(data.decode("utf-8"), object_pairs_hook=unique)
    except ValueError as error:
        raise Refused(f"not JSON: {error}") from error
    need(isinstance(value, dict) and value.get("format") == form, f"not {form}")
    need(set(value) == {"format", *members}, f"{form} has other members")
    return value


def is_count(value, least=0):
    """Whether `value` is an integer of the format."""
    return type(value) is int and least <= value < 1 << 53


def is_text(value):
    """Whether `value` is a text of the format."""
    return isinstance(value, str) and re.fullmatch(r"[ -~]{1,1024}", value) is not None


def is_hex(form, value):
    """Whether `value` is hex of the length `form` takes."""
    return isinstance(value, str) and form.fullmatch(value) is not None


def key_file(path, form, members):
    """The key file at `path`."""
    return parsed(pathlib.Path(path).read_bytes(), form, {"id", *members})


def private_key(path, passphrase_file):
    """The private seal key in the file at `path`: its bytes and its id."""
    form = "vcon-server.seal-private-key/1"
    file = key_file(path, form, {"passphrase", "key"})
    data, how = base64.b64decode(file["key"], validate=True), file["passphrase"]
    key_id = bytes.fromhex(file["id"])
    if how is not None:
        rounds, salt = how["pbkdf2_sha512_rounds"], bytes.fromhex(how["salt"])
        need(210_000 <= rounds <= 10_000_000, "the rounds are out of bounds")
        need(passphrase_file is not None, "the key file has a passphrase")
        phrase = pathlib.Path(passphrase_file).read_bytes().rstrip(b"\r\n")
        key = hashlib.pbkdf2_hmac("sha512", phrase, salt, rounds, 32)
        aad = form.encode() + b"\0" + key_id + u(rounds, 4) + salt
        data = opened(key, data[:12], aad, data[12:], "the passphrase is wrong")
    need(len(data) == 3168 + 48, "the private key has another length")
    return data, key_id


class Stream:
    """Reads the backup, and hashes and counts what it reads."""

    def __init__(self, file):
        self.file, self.hash, self.bytes = file, hashlib.sha384(), 0

    def take(self, size, part):
        """The next `size` bytes."""
        data = self.file.read(size)
        need(len(data) == size, f"cut short in its {part}")
        self.hash.update(data)
        self.bytes += size
        return data


class Header:
    """The header: whom the backup is sealed to, and who signed it."""

    def __init__(self, stream):
        fixed = stream.take(101, "header")
        need(fixed[:8] == b"VCONSEAL", "not a sealed backup")
        need(fixed[8:12] == u(1, 2) + u(1, 2), "another version or suite")
        self.backup, self.series = fixed[12:28], fixed[28:44]
        self.number = int.from_bytes(fixed[44:52], "big")
        self.signer, count = fixed[52:100], fixed[100]
        need(1 <= count <= 16, "the number of recipients")
        rest = stream.take(count * RECIPIENT + 48 + SIGNATURE, "header")
        self.bytes = fixed + rest
        self.core = self.bytes[: 101 + count * RECIPIENT]
        self.check = rest[count * RECIPIENT :][:48]
        self.signature = rest[-SIGNATURE:]
        self.recipients = [rest[n * RECIPIENT :][:RECIPIENT] for n in range(count)]
        self.ids = [recipient[:48] for recipient in self.recipients]
        need(len(set(self.ids)) == count, "a recipient is there twice")

    def backup_key(self, private, key_id, vectors):
        """The key of this backup, found with a private seal key."""
        from cryptography.hazmat.primitives.asymmetric import ec
        from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

        kem, scalar = private[:3168], int.from_bytes(private[3168:], "big")
        mine = ec.derive_private_key(scalar, ec.SECP384R1())
        ek = kem[1536:3104]
        point = mine.public_key().public_bytes(Encoding.X962, PublicFormat.UncompressedPoint)
        need(
            sha384(b"vcon-server seal-public-key/1\0", ek, point) == key_id,
            "the private key is not the one its file's id names",
        )
        need(key_id in self.ids, "the backup is not sealed to this key")
        entry = self.recipients[self.ids.index(key_id)]
        c1, c2, nonce = entry[48:1616], entry[1616:1713], entry[1713:1725]
        need(c2[0] == 4, "a point in another encoding")
        k1 = ml_kem_1024(kem, c1)
        theirs = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP384R1(), c2)
        k2 = mine.exchange(ec.ECDH(), theirs)
        fixed_info = b"".join(
            [
                label(b"key wrap, AES-256-GCM"),
                u(1, 2),
                u(1, 2),
                self.backup,
                c1,
                c2,
                ek,
                point,
                u(256, 4),
            ]
        )
        kek = mac(bytes(128), u(1, 4), k1, k2, fixed_info)[:32]
        aad = label(b"wrap") + self.backup + key_id
        why = "the private key does not open the backup"
        cek = opened(kek, nonce, aad, entry[1725:], why)
        core = sha384(self.core)
        check = mac(cek, u(1, 4), label(b"key check"), core, u(384, 4))
        need(hmac.compare_digest(check, self.check), why)
        chunk_key = mac(cek, u(1, 4), label(b"chunks"), core, u(256, 4))[:32]
        vectors.update(
            k1=k1, k2=k2, fixed_info=fixed_info, kek=kek, core_sha384=core, cek=cek
        )
        vectors.update(key_check=check, chunk_key=chunk_key)
        return chunk_key


class Records:
    """The bytes of the records, out of the chunks."""

    def __init__(self, stream, key, vectors):
        self.stream, self.key, self.vectors = stream, key, vectors
        self.number, self.last = 0, 0
        self.plain, self.at, self.marked = b"", 0, True

    def _next(self):
        need(self.marked, "a chunk marks a record where none begins")
        need(not self.last, "the records are cut short")
        frame = self.stream.take(17, "chunks")
        self.last, length = frame[0], int.from_bytes(frame[1:5], "big")
        good = (self.last == 0 and length == CHUNK) or (
            self.last == 1 and 5 <= length <= CHUNK
        )
        need(good, "a chunk's length")
        sealed = self.stream.take(length + 16, "chunks")
        aad = label(b"chunk") + u(self.number, 8) + frame[:5]
        why = f"chunk {self.number} was changed"
        self.plain = opened(self.key, frame[5:], aad, sealed, why)
        if self.number == 0:
            first = {"chunk_0_nonce": frame[5:], "chunk_0_aad": aad}
            first["chunk_0_plaintext_sha384"] = sha384(self.plain)
            self.vectors.update(first)
        self.offset = int.from_bytes(self.plain[:4], "big")
        inside = self.offset == 0xFFFFFFFF or 4 <= self.offset < length
        need(inside, "a chunk's offset")
        self.marked = self.offset == 0xFFFFFFFF
        self.begun, self.at = False, 4
        self.number += 1

    def begins(self):
        """A record begins at the next byte."""
        if self.at == len(self.plain):
            self._next()
        if not self.begun:
            need(self.offset == self.at, "a record begins where no chunk says")
            self.begun = self.marked = True

    def take(self, size):
        """The next `size` bytes."""
        parts = []
        while size:
            if self.at == len(self.plain):
                self._next()
            part = self.plain[self.at : self.at + size]
            self.at += len(part)
            size -= len(part)
            parts.append(part)
        return b"".join(parts)

    def number_of(self, size):
        """The next `size` bytes as a number."""
        return int.from_bytes(self.take(size), "big")

    def path(self):
        """The next path."""
        path = self.take(self.number_of(2))
        parts = path.split(b"/")
        good = len(path) <= 512 and PATH.fullmatch(path)
        need(good and not {b".", b".."} & set(parts), "a path no backup may hold")
        return path.decode()

    def ended(self):
        """Whether nothing is left."""
        return self.last == 1 and self.at == len(self.plain)


class Names:
    """The page's rules for order and `dropped`."""

    def __init__(self):
        self.tenants, self.open, self.sent, self.gone = {}, None, set(), set()
        self.outside, self.late = [], False

    @staticmethod
    def tenant(path):
        """The tenant's directory `path` is in."""
        parts = path.split("/")
        return "/".join(parts[:2]) if parts[0] == "tenants" and len(parts) > 2 else None

    @staticmethod
    def clash(path, others):
        """Whether `path` is a directory of one of `others`, or one of its."""
        return any(o.startswith(path + "/") or path.startswith(o + "/") for o in others)

    def file(self, path):
        """Takes a file."""
        tenant = self.tenant(path)
        if tenant is None:
            need(path != "tenants" and not path.startswith("tenants/"), "a file at tenants/")
            need(not self.outside or self.outside[-1] < path, f"{path} is out of order")
            need(not self.clash(path, self.outside), f"{path} is a directory too")
            self.outside.append(path)
            self.open = None
            return
        if tenant != self.open:
            need(tenant not in self.tenants, f"{path} comes after its group")
            self.late |= bool(self.outside)
            self.tenants[tenant], self.open = False, tenant
            self.sent, self.gone = set(), set()
        need(path not in self.sent, f"{path} is there twice")
        need(not self.clash(path, self.sent), f"{path} is a directory too")
        self.sent.add(path)

    def dropped_file(self, path):
        """Takes back a file."""
        sent = self.open and path in self.sent and path not in self.gone
        need(sent, f"{path} is taken back and was not sent")
        self.gone.add(path)

    def dropped_tenant(self, path):
        """Takes back a tenant."""
        need(self.tenants.get(path) is False, f"{path} is taken back and was not sent")
        self.tenants[path] = True
        if self.open == path:
            self.open = None


def read_records(records, names, keep):
    """Reads every record; the manifest's bytes and the totals."""
    files = dropped = size_of_all = 0
    listed = hashlib.sha384()
    while True:
        records.begins()
        kind = records.take(1)
        if kind == b"\x03":
            size = records.number_of(4)
            need(size <= 65536, "the manifest is too long")
            manifest = records.take(size)
            need(records.ended(), "something follows the manifest")
            totals = {"files": files, "dropped": dropped, "bytes": size_of_all}
            return manifest, {**totals, "list_sha384": listed.hexdigest()}
        need(kind in b"\x01\x02\x04", "a record of an unknown kind")
        path = records.path()
        listed.update(kind + u(len(path), 2) + path.encode())
        if kind == b"\x01":
            names.file(path)
            content, size, blocks = hashlib.sha384(), 0, []
            while block := records.number_of(4):
                need(block <= 1 << 20, "a block is too long")
                blocks.append(records.take(block))
                content.update(blocks[-1])
                size += block
            stated = (records.number_of(8), records.take(48))
            need(stated == (size, content.digest()), f"{path} is not as its record states")
            listed.update(u(size, 8) + stated[1])
            files, size_of_all = files + 1, size_of_all + size
            keep[path] = b"".join(blocks)
            continue
        dropped += 1
        if kind == b"\x02":
            names.dropped_file(path)
            del keep[path]
        else:
            names.dropped_tenant(path)
            for name in [name for name in keep if name.startswith(path + "/")]:
                del keep[name]


def check_place(place):
    """Refuses a `place` that is not one."""
    members = {"backup", "series", "number", "signer", "previous", "claimed_at"}
    need(isinstance(place, dict) and set(place) == members, "place has other members")
    good = is_hex(HEX16, place["backup"]) and is_hex(HEX16, place["series"])
    need(good and is_hex(HEX48, place["signer"]), "an id in place")
    need(is_count(place["number"], 1), "the number")
    need(isinstance(place["claimed_at"], str) and TIME.fullmatch(place["claimed_at"]), "the time")
    previous = place["previous"]
    if previous is not None:
        need(set(previous) == {"number", "statement"}, "previous has other members")
        need(is_hex(HEX48, previous["statement"]), "the previous statement")
        need(is_count(previous["number"], 1), "the previous number")
        need(previous["number"] < place["number"], "the previous number")


def check_root(root):
    """Refuses a `root` that is not named as its backend's are."""
    if root is None:
        return
    need(set(root) == {"backend", "key", "mount", "versions"}, "root has other members")
    versions = root["versions"]
    if root["backend"] == "file":
        good = re.fullmatch(r"[0-9a-f]{16}", root["key"]) and root["mount"] is None
        need(good and versions == [], "a master key's name")
    else:
        need(root["backend"] in ("openbao-transit", "vault-transit"), "the backend")
        need(is_text(root["key"]) and is_text(root["mount"]), "a transit key's name")
        good = versions and all(is_count(v, 1) for v in versions)
        need(good and versions == sorted(set(versions)), "the key's versions")


def read_statement(data, header, chunks, stream_bytes, stream_hash):
    """The statement, once it is about this stream."""
    members = {"place", "history", "root", "recipients", "chunks"}
    members |= {"sealed_bytes", "sealed_sha384"}
    said = parsed(data, "vcon-server.backup-statement/1", members)
    check_place(said["place"])
    check_root(said["root"])
    need(said["history"] in ("first", "continues", "log-behind"), "the history")
    first = said["place"]["previous"] is None
    need((said["history"] == "first") == first, "the history")
    place = said["place"]
    same = (
        place["backup"] == header.backup.hex()
        and place["series"] == header.series.hex()
        and place["number"] == header.number
        and place["signer"] == header.signer.hex()
        and said["recipients"] == [i.hex() for i in header.ids]
        and said["chunks"] == chunks
        and said["sealed_bytes"] == stream_bytes
        and said["sealed_sha384"] == stream_hash
    )
    need(same, "the statement is about another stream")
    return said


def read_manifest(data, totals, statement, names):
    """The manifest, once it agrees with everything else."""
    members = {"place", "server_version", "kind", "source_end", "data", *totals}
    said = parsed(data, "vcon-server.backup-manifest/1", members)
    need(said["place"] == statement["place"], "manifest and statement of two backups")
    need({name: said[name] for name in totals} == totals, "the manifest counts other files")
    need(is_text(said["server_version"]), "the release")
    of = said["data"]
    if said["kind"] == "data-directory":
        need(said["source_end"] == "files" and statement["root"] is not None, "the kind")
        members = {"catalog_version", "transit_address", "tenants", "versions", "objects_from"}
        need(isinstance(of, dict) and set(of) == members, "data has other members")
        good = all(is_count(of[n]) for n in ("catalog_version", "tenants", "versions"))
        texts = (of["transit_address"], of["objects_from"])
        need(good and all(t is None or is_text(t) for t in texts), "a member of data")
        need(not names.late, "a tenant after the registry")
    else:
        need(said["kind"] == "files" and of is None and statement["root"] is None, "the kind")
        ends = ("files", "program-succeeded", "not-checked")
        need(said["source_end"] in ends, "the source's end")
    return said


def read_backup(file, private, key_id, signer, vectors):
    """Every file the backup keeps, with its statement and manifest."""
    stream = Stream(file)
    header = Header(stream)
    need(header.signer == bytes.fromhex(signer["id"]), "signed by another key")
    public = base64.b64decode(signer["ml_dsa_87"], validate=True)
    need(
        sha384(b"vcon-server signing-public-key/1\0", public) == header.signer,
        "the signer's file is not its id's",
    )
    message = label(b"header") + sha384(header.core) + header.check
    signed_by(public, message, header.signature, "header")
    records = Records(stream, header.backup_key(private, key_id, vectors), vectors)
    names, keep = Names(), {}
    manifest, totals = read_records(records, names, keep)
    again = stream.take(len(header.bytes), "end")
    need(again == header.bytes, "the two headers differ")
    counted = (stream.bytes, stream.hash.hexdigest())
    size = stream.take(4, "end")
    need(int.from_bytes(size, "big") <= 65536, "the statement is too long")
    statement = stream.take(int.from_bytes(size, "big"), "end")
    signature = stream.take(SIGNATURE, "end")
    signed_by(public, label(b"statement") + statement, signature, "statement")
    footer = b"VCONSEND" + u(len(header.bytes), 4) + size
    need(stream.take(16, "end") == footer, "the footer")
    need(file.read(1) == b"", "something follows the end")
    said = read_statement(statement, header, records.number, *counted)
    return keep, said, read_manifest(manifest, totals, said, names)


def main(argv=None):
    """Runs the reader."""
    parser = argparse.ArgumentParser(description="Opens a sealed backup without vcon-server.")
    parser.add_argument("backup")
    parser.add_argument("--key", required=True)
    parser.add_argument("--signer", required=True)
    parser.add_argument("--passphrase-file")
    parser.add_argument("--to")
    parser.add_argument("--vectors", help="write the values on the way as JSON")
    args = parser.parse_args(argv)
    vectors = {}
    try:
        private, key_id = private_key(args.key, args.passphrase_file)
        signer = key_file(args.signer, "vcon-server.signing-public-key/1", {"ml_dsa_87"})
        with open(args.backup, "rb") as file:
            keep, statement, manifest = read_backup(file, private, key_id, signer, vectors)
    except Refused as why:
        print(f"read_sealed_backup: refused: {why}", file=sys.stderr)
        return 1
    if args.to:
        root = pathlib.Path(args.to)
        root.mkdir(mode=0o700)
        for name, content in keep.items():
            (root / name).parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            (root / name).write_bytes(content)
    if args.vectors:
        text = json.dumps({n: v.hex() for n, v in vectors.items()}, indent=2, sort_keys=True)
        pathlib.Path(args.vectors).write_text(text + "\n", encoding="utf-8")
    kept = {name: hashlib.sha384(content).hexdigest() for name, content in keep.items()}
    print(json.dumps({"statement": statement, "manifest": manifest, "files": kept}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
