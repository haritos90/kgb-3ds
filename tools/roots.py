"""Writes the compact list of root certificates the console checks servers against.

The one input is Mozilla's certdata.txt, the file NSS builds its roots from,
at the commit server/src/net/anchors/source.tsv names: its address, the
commit, the commit's time and the file's SHA-256. The tool refuses any other
bytes, so anyone can fetch the same file and rebuild the same list; the
command is at the end of this help. To move to a newer list, write the new
commit's address, commit, time and SHA-256 into source.tsv, then run it.

A root is kept when certdata.txt trusts it to issue for servers
(CKA_TRUST_SERVER_AUTH CKT_NSS_TRUSTED_DELEGATOR), with what the console
enforces of it: its subject name, its key, the path length its basic
constraints allow, and its server distrust date
(CKA_NSS_SERVER_DISTRUST_AFTER), after which no leaf it issued passes. A root
is left out when the console could not enforce it:

    name limits      a Name Constraints extension, or limits NSS keeps in
                     its own code: tools/roots/limited.tsv lists each such
                     subject as NSS spells it, with the place that names it
    key              a key the checker cannot use: P-521, or RSA outside
                     2048 to 4096 bits or with an exponent it refuses

The list's date is the commit's time. The output (by default
server/src/net/anchors/roots.bin) holds, all numbers big-endian: MAGIC, the
date as seconds since 1970 (8 bytes), the count of roots (2 bytes), then per
root its subject and its SubjectPublicKeyInfo, each whole DER after a 2-byte
length, its distrust date in seconds (8 bytes, all ones for none) and its
path length (1 byte, 255 for none). Roots that are the same are kept once.
Then come the count of the subjects limited.tsv lists (2 bytes) and each
subject, whole DER after a 2-byte length: NSS limits the names under every
certificate with one, so the console refuses a chain that sends one.

With --check the tool writes nothing: it says whether the list at --out is
what the input gives.

Usage: python3 -I tools/roots.py CERTDATA [--check] [--out PATH] [--source PATH] [--limited PATH]
"""
import argparse
import calendar
import hashlib
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
OUT = os.path.join(ROOT, "server", "src", "net", "anchors", "roots.bin")
SOURCE = os.path.join(ROOT, "server", "src", "net", "anchors", "source.tsv")
LIMITED = os.path.join(HERE, "roots", "limited.tsv")
SOURCE_KEYS = ("address", "commit", "committed", "sha256")
LIMITED_HEADER = "subject\tplace\tname"
MAGIC = b"roots-v3\n"
NO_DATE = (1 << 64) - 1
NO_LENGTH = 0xFF
TRUSTED_FOR_SERVERS = "CKT_NSS_TRUSTED_DELEGATOR"
UTC_TIME = re.compile(rb"(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})Z")
SEQUENCE, INTEGER, BIT_STRING, OBJECT_ID, OCTET_STRING = 0x30, 0x02, 0x03, 0x06, 0x04
VERSION_TAG, EXTENSIONS_TAG = 0xA0, 0xA3
BASIC_CONSTRAINTS = bytes([0x55, 0x1D, 0x13])
NAME_CONSTRAINTS = bytes([0x55, 0x1D, 0x1E])
# Key identifiers the checker takes, as in server/src/x509/key.rs.
P256 = bytes.fromhex("06072a8648ce3d020106082a8648ce3d030107")
P384 = bytes.fromhex("06072a8648ce3d020106052b81040022")
ED25519 = bytes.fromhex("06032b6570")
RSA = bytes.fromhex("06092a864886f70d0101010500")
RSA_BITS = (2048, 4096)
RSA_EXPONENTS = (3, 0x1FFFF)
LENGTH_MAX = 0xFFFF


def element(der, at):
    """The element at `at`: its tag, its value's start and its end."""
    tag, length = der[at], der[at + 1]
    at += 2
    if length & 0x80:
        count = length & 0x7F
        if count == 0 or count > 3:
            raise ValueError("unsupported DER length")
        length = int.from_bytes(der[at:at + count], "big")
        at += count
    end = at + length
    if end > len(der):
        raise ValueError("DER runs past its end")
    return tag, at, end


def children(der, start, end):
    """The elements between `start` and `end`, each (tag, value start, end, whole start)."""
    found = []
    while start < end:
        tag, value, stop = element(der, start)
        found.append((tag, value, stop, start))
        start = stop
    return found


class Root:
    """What the console keeps of one certificate, and what it must leave out."""

    def __init__(self, der, distrust=None):
        _, value, end = element(der, 0)
        _, signed, signed_end, _ = children(der, value, end)[0]
        fields = children(der, signed, signed_end)
        if fields[0][0] == VERSION_TAG:
            fields = fields[1:]
        whole = lambda field: der[field[3]:field[2]]
        self.subject, self.key = whole(fields[4]), whole(fields[5])
        self.name = common_name(der, fields[4])
        self.extensions = extensions_of(der, fields[6:])
        self.distrust = distrust
        constraints = self.extensions.get(BASIC_CONSTRAINTS)
        self.path_length = path_length(constraints) if constraints else None

    def refusal(self, limited):
        """Why the console cannot keep this root as it is, or None."""
        if NAME_CONSTRAINTS in self.extensions:
            return "name limits"
        if self.subject in limited:
            return f"name limits in NSS, {limited[self.subject]}"
        return key_refusal(self.key)

    def limits(self):
        return (self.distrust, self.path_length)


def common_name(der, field):
    """The subject's common name, else its last attribute: for the summary only."""
    name = ""
    for _, rdn, rdn_end, _ in children(der, field[1], field[2]):
        for _, pair, pair_end, _ in children(der, rdn, rdn_end):
            (_, oid, oid_end, _), (_, text, text_end, _) = children(der, pair, pair_end)[:2]
            if der[oid:oid_end] == b"\x55\x04\x03" or not name:
                name = der[text:text_end].decode("utf-8", "replace")
    return name


def extensions_of(der, rest):
    """Each extension's value, by its identifier."""
    found = {}
    for tag, value, _, _ in rest:
        if tag != EXTENSIONS_TAG:
            continue
        _, inner, inner_end = element(der, value)
        for _, extension, extension_end, _ in children(der, inner, inner_end):
            parts = children(der, extension, extension_end)
            found[der[parts[0][1]:parts[0][2]]] = der[parts[-1][1]:parts[-1][2]]
    return found


def path_length(constraints):
    """The path length a basic constraints value allows, or None."""
    _, value, end = element(constraints, 0)
    lengths = [constraints[start:stop] for tag, start, stop, _ in children(constraints, value, end) if tag == INTEGER]
    return int.from_bytes(lengths[0], "big") if lengths else None


def key_refusal(info):
    """Why the checker cannot use the key in `info`, or None."""
    _, value, end = element(info, 0)
    (_, algorithm, algorithm_end, _), (_, bits, bits_end, _) = children(info, value, end)
    identifier = info[algorithm:algorithm_end]
    if identifier in (P256, P384, ED25519):
        return None
    if identifier != RSA:
        return "key: P-521" if identifier.endswith(b"\x2b\x81\x04\x00\x23") else "key: unknown algorithm"
    key = info[bits + 1:bits_end]
    _, inner, inner_end = element(key, 0)
    (_, modulus, modulus_end, _), (_, exponent, exponent_end, _) = children(key, inner, inner_end)
    modulus = int.from_bytes(key[modulus:modulus_end], "big")
    exponent = int.from_bytes(key[exponent:exponent_end], "big")
    if not RSA_BITS[0] <= modulus.bit_length() <= RSA_BITS[1] or modulus % 2 == 0:
        return f"key: RSA-{modulus.bit_length()}"
    if exponent % 2 == 0 or not RSA_EXPONENTS[0] <= exponent <= RSA_EXPONENTS[1]:
        return f"key: RSA exponent {exponent}"
    return None


def objects(certdata):
    """Each object of certdata.txt: its attributes' values by name."""
    found, lines = [], iter(certdata.splitlines())
    for line in lines:
        parts = line.split(None, 2)
        if line.startswith("#") or len(parts) < 2:
            continue
        attribute, kind = parts[0], parts[1]
        value = octal(lines) if kind == "MULTILINE_OCTAL" else parts[2] if len(parts) > 2 else ""
        if attribute == "CKA_CLASS":
            found.append({})
        if found:
            found[-1][attribute] = value
    return found


def octal(lines):
    """The bytes of a MULTILINE_OCTAL block, up to its END."""
    data = bytearray()
    for line in lines:
        if line == "END":
            return bytes(data)
        data += bytes(int(digits, 8) for digits in line.split("\\")[1:])
    raise ValueError("an octal block has no END")


def utc_time(text):
    """Seconds since 1970 of a UTCTime such as 241130235959Z."""
    found = UTC_TIME.fullmatch(text)
    if not found:
        raise ValueError(f"not a UTCTime: {text!r}")
    year, month, day, hour, minute, second = (int(part) for part in found.groups())
    return calendar.timegm((year + (2000 if year < 50 else 1900), month, day, hour, minute, second))


def listed(certdata):
    """The certificates trusted for servers, with their distrust dates, and the names of the others."""
    certificates, trusted = [], set()
    for entry in objects(certdata):
        place = (entry.get("CKA_ISSUER"), entry.get("CKA_SERIAL_NUMBER"))
        if entry["CKA_CLASS"] == "CKO_CERTIFICATE":
            certificates.append((place, entry))
        elif entry["CKA_CLASS"] == "CKO_NSS_TRUST" and entry.get("CKA_TRUST_SERVER_AUTH") == TRUSTED_FOR_SERVERS:
            trusted.add(place)
    kept, others = [], []
    for place, entry in certificates:
        if place not in trusted:
            others.append(entry.get("CKA_LABEL", "").strip('"'))
            continue
        distrust = entry.get("CKA_NSS_SERVER_DISTRUST_AFTER")
        kept.append((entry["CKA_VALUE"], utc_time(distrust) if isinstance(distrust, bytes) else None))
    return kept, others


def compact(roots, date, limited=()):
    """The output file's bytes: the roots, then the `limited` subjects."""
    out = bytearray(MAGIC)
    out += date.to_bytes(8, "big") + len(roots).to_bytes(2, "big")
    for root in roots:
        for part in (root.subject, root.key):
            if len(part) > LENGTH_MAX:
                raise ValueError(f"{root.name}: a part is too long")
            out += len(part).to_bytes(2, "big") + part
        if root.path_length is not None and root.path_length >= NO_LENGTH:
            raise ValueError(f"{root.name}: path length {root.path_length} does not fit")
        length = NO_LENGTH if root.path_length is None else root.path_length
        out += (NO_DATE if root.distrust is None else root.distrust).to_bytes(8, "big") + bytes([length])
    out += len(limited).to_bytes(2, "big")
    for subject in limited:
        if len(subject) > LENGTH_MAX:
            raise ValueError("a limited subject is too long")
        out += len(subject).to_bytes(2, "big") + subject
    return bytes(out)


def sort(certdata, limited):
    """The roots kept, each left out with why, and the names not trusted for servers."""
    certificates, others = listed(certdata)
    kept, dropped, seen = [], [], {}
    for der, distrust in certificates:
        root = Root(der, distrust)
        why = root.refusal(limited)
        if why:
            dropped.append((root.name, why))
            continue
        same = seen.get((root.subject, root.key))
        if same is not None and same != root.limits():
            raise ValueError(f"{root.name}: listed twice with other limits")
        if same is None:
            seen[(root.subject, root.key)] = root.limits()
            kept.append(root)
    return kept, dropped, others


def read_source(path):
    """The recorded input: its address, commit, commit time and SHA-256."""
    with open(path, encoding="utf-8") as file:
        rows = dict(line.split("\t", 1) for line in file.read().splitlines())
    if tuple(rows) != SOURCE_KEYS or rows["commit"] not in rows["address"]:
        raise ValueError(f"{path}: rows {', '.join(SOURCE_KEYS)}, the commit in the address")
    return rows


def read_limited(path):
    """Subjects NSS limits in its own code, by DER, with where."""
    with open(path, encoding="utf-8") as file:
        header, *rows = file.read().splitlines()
    if header != LIMITED_HEADER:
        raise ValueError(f"{path}: the header is {LIMITED_HEADER!r}")
    found = {}
    for row in rows:
        subject, place, name = row.split("\t")
        found[bytes.fromhex(subject)] = f"{name} at {place}"
    return found


def committed(recorded):
    return calendar.timegm(time.strptime(recorded["committed"], "%Y-%m-%dT%H:%M:%SZ"))


def rebuild(recorded):
    """The commands that rebuild the list in the repository."""
    return f"curl -fsSLo certdata.txt {recorded['address']}\npython3 -I tools/roots.py certdata.txt"


def main(argv):
    epilog = "To rebuild the list in the repository:\n\n" + rebuild(read_source(SOURCE))
    formatter = argparse.RawDescriptionHelpFormatter
    parser = argparse.ArgumentParser(description=__doc__, epilog=epilog, formatter_class=formatter)
    parser.add_argument("certdata", help="Mozilla's certdata.txt, as source.tsv records it")
    parser.add_argument("--check", action="store_true", help="compare with the list at --out; write nothing")
    parser.add_argument("--out", default=OUT)
    parser.add_argument("--source", default=SOURCE)
    parser.add_argument("--limited", default=LIMITED)
    args = parser.parse_args(argv)
    recorded = read_source(args.source)
    with open(args.certdata, "rb") as file:
        data = file.read()
    if hashlib.sha256(data).hexdigest() != recorded["sha256"]:
        parser.error(f"{args.certdata} is not the input {args.source} records; fetch it:\n{rebuild(recorded)}")
    limited = read_limited(args.limited)
    kept, dropped, others = sort(data.decode("utf-8"), limited)
    out = compact(kept, committed(recorded), list(limited))
    where = os.path.relpath(args.out, ROOT)
    if args.check:
        with open(args.out, "rb") as file:
            same = file.read() == out
        print(f"{where} {'is' if same else 'is not'} the list commit {recorded['commit'][:12]} gives")
        return 0 if same else 1
    with open(args.out, "wb") as file:
        file.write(out)
    print(f"{len(kept)} roots kept, {len(out)} bytes, in {where}")
    for root in kept:
        if root.limits() != (None, None):
            distrust = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(root.distrust)) if root.distrust else "none"
            print(f"kept with distrust date {distrust}, path length {root.path_length}: {root.name}")
    for name, why in dropped:
        print(f"left out ({why}): {name}")
    print(f"{len(others)} roots trusted for other uses only")
    print(f"{len(limited)} subjects NSS limits by name carried, so no chain may send one")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
