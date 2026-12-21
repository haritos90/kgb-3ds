"""Tests tools/roots.py with certificates made here; no network.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import calendar
import contextlib
import hashlib
import io
import os
import shutil
import unittest

import roots

HERE = os.path.dirname(os.path.abspath(__file__))
SCRATCH = os.path.join(HERE, "..", "target", "roots-tool-unit")
EC_KEY = bytes.fromhex("06072a8648ce3d0201")
P521 = bytes.fromhex("06052b81040023")
ECDSA_SHA256 = bytes.fromhex("06082a8648ce3d040302")
COMMON_NAME = bytes.fromhex("550403")
SUBJECT_KEY_ID = bytes.fromhex("55 1d 0e")
LISTED = calendar.timegm((2026, 11, 16, 23, 55, 57))
DISTRUSTED = calendar.timegm((2026, 9, 14, 23, 59, 59))
COMMIT = "0123456789abcdef0123456789abcdef01234567"


def tlv(tag, content):
    length = len(content)
    if length < 0x80:
        return bytes([tag, length]) + content
    count = (length.bit_length() + 7) // 8
    return bytes([tag, 0x80 | count]) + length.to_bytes(count, "big") + content


def sequence(*parts):
    return tlv(0x30, b"".join(parts))


def integer(value):
    data = value.to_bytes((value.bit_length() + 8) // 8, "big")
    return tlv(0x02, data)


def name(common):
    pair = sequence(tlv(0x06, COMMON_NAME), tlv(0x0C, common.encode()))
    return sequence(tlv(0x31, pair))


def key_info(identifier, key):
    return sequence(tlv(0x30, identifier), tlv(0x03, b"\x00" + key))


def rsa(bits, exponent=65537):
    modulus = (1 << (bits - 1)) | 1
    return key_info(roots.RSA, sequence(integer(modulus), integer(exponent)))


def p256(seed):
    return key_info(roots.P256, b"\x04" + bytes([seed]) * 64)


def extension(oid, value=b"\x30\x00"):
    return sequence(tlv(0x06, oid), tlv(0x04, value))


def constraints(length):
    """Basic constraints of an authority, with `length` if any."""
    flag = tlv(0x01, b"\xff")
    return extension(roots.BASIC_CONSTRAINTS, sequence(flag, integer(length)) if length is not None else sequence(flag))


def certificate(common, info, extensions=()):
    validity = sequence(tlv(0x17, b"200101000000Z"), tlv(0x17, b"400101000000Z"))
    fields = [tlv(0xA0, integer(2)), integer(1), sequence(tlv(0x06, ECDSA_SHA256)), name(common), validity]
    fields += [name(common), info]
    if extensions:
        fields.append(tlv(0xA3, sequence(*extensions)))
    return sequence(sequence(*fields), sequence(tlv(0x06, ECDSA_SHA256)), tlv(0x03, b"\x00\x01"))


def octal(data):
    return "".join(f"\\{byte:03o}" for byte in data)


def entry(der, serial, trust="CKT_NSS_TRUSTED_DELEGATOR", distrust=None):
    """A certificate object and its trust object, as certdata.txt writes them."""
    issuer = octal(der[:8])
    lines = ["# Certificate", "CKA_CLASS CK_OBJECT_CLASS CKO_CERTIFICATE", 'CKA_LABEL UTF8 "Made"']
    lines += ["CKA_ISSUER MULTILINE_OCTAL", issuer, "END", "CKA_SERIAL_NUMBER MULTILINE_OCTAL", octal(serial), "END"]
    lines += ["CKA_VALUE MULTILINE_OCTAL", octal(der), "END"]
    if distrust:
        lines += ["CKA_NSS_SERVER_DISTRUST_AFTER MULTILINE_OCTAL", octal(distrust), "END"]
    else:
        lines += ["CKA_NSS_SERVER_DISTRUST_AFTER CK_BBOOL CK_FALSE"]
    lines += ["", "CKA_CLASS CK_OBJECT_CLASS CKO_NSS_TRUST", "CKA_ISSUER MULTILINE_OCTAL", issuer, "END"]
    lines += ["CKA_SERIAL_NUMBER MULTILINE_OCTAL", octal(serial), "END", f"CKA_TRUST_SERVER_AUTH CK_TRUST {trust}"]
    return "\n".join(lines) + "\n\n"


def certdata(*entries):
    return "BEGINDATA\nCKA_CLASS CK_OBJECT_CLASS CKO_NSS_BUILTIN_ROOT_LIST\n\n" + "".join(entries)


def read(data):
    """The output's date, its (subject, key, distrust, path length) roots, and its limited subjects."""
    assert data.startswith(roots.MAGIC)
    at = len(roots.MAGIC)
    date, count = int.from_bytes(data[at:at + 8], "big"), int.from_bytes(data[at + 8:at + 10], "big")
    at += 10
    found = []
    for _ in range(count):
        parts = []
        for _ in range(2):
            length = int.from_bytes(data[at:at + 2], "big")
            parts.append(data[at + 2:at + 2 + length])
            at += 2 + length
        distrust, length = int.from_bytes(data[at:at + 8], "big"), data[at + 8]
        at += 9
        found.append((*parts, None if distrust == roots.NO_DATE else distrust, None if length == 255 else length))
    count, at = int.from_bytes(data[at:at + 2], "big"), at + 2
    limited = []
    for _ in range(count):
        length = int.from_bytes(data[at:at + 2], "big")
        limited.append(data[at + 2:at + 2 + length])
        at += 2 + length
    assert at == len(data), "nothing after the last limited subject"
    return date, found, limited


class Sorting(unittest.TestCase):
    def test_a_root_trusted_for_servers_is_kept_with_its_limits(self):
        der = certificate("Example Root", p256(1), [extension(SUBJECT_KEY_ID), constraints(1)])
        kept, dropped, others = roots.sort(certdata(entry(der, b"\x01", distrust=b"260914235959Z")), {})
        self.assertEqual((dropped, others), ([], []))
        self.assertEqual(read(roots.compact(kept, LISTED)), (LISTED, [(name("Example Root"), p256(1), DISTRUSTED, 1)], []))
        plain = certificate("Plain Root", p256(2), [constraints(None)])
        kept, _, _ = roots.sort(certdata(entry(plain, b"\x02")), {})
        self.assertEqual(read(roots.compact(kept, LISTED))[1], [(name("Plain Root"), p256(2), None, None)])

    def test_subjects_nss_limits_follow_the_roots(self):
        kept, _, _ = roots.sort(certdata(entry(certificate("Open", p256(11)), b"\x11")), {})
        limited = [name("Limited One"), name("Limited Two")]
        self.assertEqual(read(roots.compact(kept, LISTED, limited))[2], limited)

    def test_only_roots_trusted_for_servers_are_kept(self):
        servers, mail = certificate("Server Root", p256(3)), certificate("Mail Root", p256(4))
        data = certdata(entry(servers, b"\x03"), entry(mail, b"\x04", "CKT_NSS_MUST_VERIFY_TRUST", b"241130235959Z"))
        kept, dropped, others = roots.sort(data, {})
        self.assertEqual(([root.name for root in kept], dropped, others), (["Server Root"], [], ["Made"]))

    def test_name_limits_leave_a_root_out(self):
        limited = certificate("Limited Root", p256(5), [extension(roots.NAME_CONSTRAINTS)])
        in_code = certificate("Limited In Code", p256(6))
        data = certdata(entry(limited, b"\x05"), entry(in_code, b"\x06"), entry(certificate("Open", p256(7)), b"\x07"))
        kept, dropped, _ = roots.sort(data, {name("Limited In Code"): "genname.c:9"})
        self.assertEqual([root.name for root in kept], ["Open"])
        why = [("Limited Root", "name limits"), ("Limited In Code", "name limits in NSS, genname.c:9")]
        self.assertEqual(dropped, why)

    def test_keys_the_checker_cannot_use_leave_a_root_out(self):
        unusable = [
            ("P-521", key_info(EC_KEY + P521, b"\x04" + b"\x05" * 132), "key: P-521"),
            ("Short", rsa(1024), "key: RSA-1024"),
            ("Long", rsa(8192), "key: RSA-8192"),
            ("One", rsa(2048, 1), "key: RSA exponent 1"),
            ("Even", rsa(2048, 65536), "key: RSA exponent 65536"),
            ("Large", rsa(2048, 0x20001), "key: RSA exponent 131073"),
            ("Bare", key_info(tlv(0x06, bytes.fromhex("2a864886f70d010101")), b"\x30\x00"), "key: unknown algorithm"),
        ]
        usable = [("RSA-2048", rsa(2048)), ("RSA-4096", rsa(4096, 3)), ("P-256", p256(8))]
        ders = [certificate(common, info) for common, info, _ in unusable] + [certificate(*pair) for pair in usable]
        kept, dropped, _ = roots.sort(certdata(*(entry(der, bytes([at])) for at, der in enumerate(ders))), {})
        self.assertEqual(dropped, [(common, why) for common, _, why in unusable])
        self.assertEqual([root.name for root in kept], [common for common, _ in usable])

    def test_the_same_root_twice_is_kept_once_and_only_with_the_same_limits(self):
        der = certificate("Twice Root", p256(9))
        kept, _, _ = roots.sort(certdata(entry(der, b"\x09"), entry(der, b"\x0a")), {})
        self.assertEqual(len(kept), 1)
        other = certdata(entry(der, b"\x09"), entry(der, b"\x0a", distrust=b"260914235959Z"))
        with self.assertRaises(ValueError):
            roots.sort(other, {})

    def test_distrust_dates_read_as_utc_seconds(self):
        self.assertEqual(roots.utc_time(b"260914235959Z"), DISTRUSTED)
        self.assertEqual(roots.utc_time(b"991231235959Z"), calendar.timegm((1999, 12, 31, 23, 59, 59)))
        for wrong in (b"20260914235959Z", b"260914235959", b"2609142359Z"):
            with self.assertRaises(ValueError):
                roots.utc_time(wrong)


class Writing(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.input = os.path.join(SCRATCH, "certdata.txt")
        data = certdata(entry(certificate("Kept Root", p256(10)), b"\x0b"), entry(certificate("Short", rsa(1024)), b"\x0c"))
        with open(self.input, "w", encoding="utf-8") as file:
            file.write(data)
        self.source = self.record(hashlib.sha256(data.encode()).hexdigest())
        self.limited = os.path.join(SCRATCH, "limited.tsv")
        with open(self.limited, "w", encoding="utf-8") as file:
            file.write(roots.LIMITED_HEADER + "\n")
        self.out = os.path.join(SCRATCH, "roots.bin")

    def record(self, sha256, name="source.tsv"):
        path = os.path.join(SCRATCH, name)
        address = f"https://example.org/{COMMIT}/certdata.txt"
        with open(path, "w", encoding="utf-8") as file:
            file.write(f"address\t{address}\ncommit\t{COMMIT}\ncommitted\t2026-11-16T23:55:57Z\nsha256\t{sha256}\n")
        return path

    def run_tool(self, *more, source=None):
        said = io.StringIO()
        arguments = [self.input, "--out", self.out, "--source", source or self.source, "--limited", self.limited]
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            try:
                code = roots.main([*arguments, *more])
            except SystemExit as exit:
                code = exit.code
        return code, said.getvalue()

    def test_the_list_takes_the_commits_date_and_says_what_it_left_out(self):
        with open(self.limited, "a", encoding="utf-8") as file:
            file.write(f"{name('Elsewhere').hex()}\tgenname.c:1\tElsewhere\n")
        code, said = self.run_tool()
        self.assertEqual(code, 0)
        with open(self.out, "rb") as file:
            found = read(file.read())
        self.assertEqual(found, (LISTED, [(name("Kept Root"), p256(10), None, None)], [name("Elsewhere")]))
        self.assertIn("left out (key: RSA-1024): Short", said)

    def test_only_the_recorded_input_is_read(self):
        code, said = self.run_tool(source=self.record("00" * 32, "other.tsv"))
        self.assertEqual((code, os.path.exists(self.out)), (2, False))
        self.assertIn(f"curl -fsSLo certdata.txt https://example.org/{COMMIT}/certdata.txt", said)
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            roots.main([])

    def test_check_compares_the_list_with_what_the_input_gives(self):
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual(self.run_tool("--check")[0], 0)
        with open(self.out, "r+b") as file:
            file.seek(len(roots.MAGIC))
            file.write(b"\x01")
        self.assertEqual(self.run_tool("--check")[0], 1)

    def test_the_committed_source_and_exclusions_read(self):
        recorded = roots.read_source(roots.SOURCE)
        self.assertEqual(roots.committed(recorded), LISTED)
        self.assertIn(recorded["commit"], recorded["address"])
        limited = roots.read_limited(roots.LIMITED)
        self.assertEqual(len(limited), 2)
        for subject, place in limited.items():
            self.assertEqual(roots.element(subject, 0)[2], len(subject))
            self.assertIn(f"{recorded['commit']}:security/nss/lib/certdb/genname.c:", place)

    def test_the_committed_list_reads_and_every_key_is_usable(self):
        with open(roots.OUT, "rb") as file:
            date, found, limited = read(file.read())
        self.assertEqual(limited, list(roots.read_limited(roots.LIMITED)))
        self.assertGreater(len(found), 100)
        self.assertEqual(date, LISTED)
        self.assertTrue(all(roots.key_refusal(key) is None for _, key, _, _ in found))
        self.assertEqual(sorted(distrust for _, _, distrust, _ in found if distrust), [
            calendar.timegm((2026, 4, 15, 23, 59, 59)),
            calendar.timegm((2026, 8, 6, 7, 1, 0)),
            DISTRUSTED,
            calendar.timegm((2026, 11, 16, 23, 59, 59)),
        ])
        self.assertEqual(sorted(length for _, _, _, length in found if length is not None), [1, 4])


if __name__ == "__main__":
    unittest.main()
