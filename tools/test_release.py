"""Tests the release signing: the committed key and tools/sign.sh.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import base64
import hashlib
import os
import re
import shutil
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PUBLIC = os.path.join(HERE, "release.pub")
SIGN = os.path.join(HERE, "sign.sh")
SIGNATURE_RS = os.path.join(HERE, "..", "server", "src", "signature.rs")
SCRATCH = os.path.join(HERE, "..", "target", "release-tool-unit")
ED25519_PREFIX = bytes.fromhex("302a300506032b6570032100")
KEY_BYTES = 32
BEGIN = "-----BEGIN PUBLIC KEY-----"
END = "-----END PUBLIC KEY-----"


def openssl(*args):
    return subprocess.run(["openssl", *args], capture_output=True, check=False)


def has_ed25519():
    try:
        return openssl("genpkey", "-algorithm", "ed25519").returncode == 0
    except OSError:
        return False


class ReleaseKey(unittest.TestCase):
    def test_the_public_key_file_is_the_key_the_app_trusts(self):
        with open(SIGNATURE_RS, encoding="utf-8") as file:
            body = re.search(r"RELEASE_KEY: Key = Key\(\[(.*?)\]\)", file.read(), re.DOTALL).group(1)
        key = bytes(int(byte, 16) for byte in re.findall(r"0x([0-9a-fA-F]{2})", body))
        with open(PUBLIC, encoding="ascii") as file:
            lines = file.read().split("\n")
        self.assertEqual(lines[0], BEGIN)
        der = base64.b64decode("".join(lines[1 : lines.index(END)]))
        self.assertEqual(len(key), KEY_BYTES)
        self.assertEqual(der, ED25519_PREFIX + key)


@unittest.skipUnless(has_ed25519(), "openssl without Ed25519")
class Sign(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        self.key = os.path.join(SCRATCH, "stand-in.pem")
        self.public = os.path.join(SCRATCH, "stand-in.pub")
        openssl("genpkey", "-algorithm", "ed25519", "-out", self.key)
        openssl("pkey", "-in", self.key, "-pubout", "-out", self.public)
        package = b"not a real package"
        with open(os.path.join(SCRATCH, "kgb.cia"), "wb") as file:
            file.write(package)
        self.digest = hashlib.sha256(package).hexdigest()

    def sign(self, digest):
        with open(os.path.join(SCRATCH, "version.txt"), "w", encoding="utf-8") as file:
            file.write(f"1.2.3\t{digest}\n")
        env = dict(os.environ, KGB_PUBLIC_KEY=self.public)
        return subprocess.run(["sh", SIGN, SCRATCH, self.key], env=env, capture_output=True, check=False)

    def signature(self):
        return os.path.join(SCRATCH, "version.txt.sig")

    def test_a_version_file_naming_the_package_is_signed(self):
        self.assertEqual(self.sign(self.digest).returncode, 0)
        args = ["pkeyutl", "-verify", "-pubin", "-inkey", self.public, "-rawin"]
        found = openssl(*args, "-in", os.path.join(SCRATCH, "version.txt"), "-sigfile", self.signature())
        self.assertEqual(found.returncode, 0)

    def test_a_version_file_naming_another_package_is_refused(self):
        self.assertEqual(self.sign(self.digest).returncode, 0)
        self.assertNotEqual(self.sign("0" * len(self.digest)).returncode, 0)
        self.assertFalse(os.path.exists(self.signature()))

    def test_a_key_that_is_not_the_trusted_one_is_refused(self):
        self.public = PUBLIC
        self.assertNotEqual(self.sign(self.digest).returncode, 0)
        self.assertFalse(os.path.exists(self.signature()))
        self.assertFalse(os.path.exists(self.signature() + ".part"))
