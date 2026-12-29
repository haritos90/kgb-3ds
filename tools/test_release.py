"""Tests what a release is built from, its record and its signing.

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
TREE = os.path.join(HERE, "release-tree.sh")
RECORD = os.path.join(HERE, "build-info.sh")
SIGNATURE_RS = os.path.join(HERE, "..", "server", "src", "signature.rs")
SCRATCH = os.path.join(HERE, "..", "target", "release-tool-unit")
REPO = os.path.join(HERE, "..", "target", "release-tree-unit")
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
        self.tools = os.path.join(SCRATCH, "repository", "tools")
        os.makedirs(self.tools)
        shutil.copy(SIGN, self.tools)
        self.out = os.path.join(SCRATCH, "out")
        os.makedirs(self.out)
        self.key = os.path.join(SCRATCH, "stand-in.pem")
        self.public = os.path.join(SCRATCH, "stand-in.pub")
        openssl("genpkey", "-algorithm", "ed25519", "-out", self.key)
        openssl("pkey", "-in", self.key, "-pubout", "-out", self.public)
        package = b"not a real package"
        with open(os.path.join(self.out, "kgb.cia"), "wb") as file:
            file.write(package)
        self.digest = hashlib.sha256(package).hexdigest()

    def sign(self, digest):
        with open(os.path.join(self.out, "version.txt"), "w", encoding="utf-8") as file:
            file.write(f"1.2.3\t{digest}\n")
        env = dict(os.environ, KGB_PUBLIC_KEY=self.public)
        command = ["sh", os.path.join(self.tools, "sign.sh"), self.out, self.key]
        return subprocess.run(command, env=env, capture_output=True, text=True, check=False)

    def signature(self):
        return os.path.join(SCRATCH, "out", "version.txt.sig")

    def test_a_version_file_naming_the_package_is_signed(self):
        self.assertEqual(self.sign(self.digest).returncode, 0)
        args = ["pkeyutl", "-verify", "-pubin", "-inkey", self.public, "-rawin"]
        found = openssl(*args, "-in", os.path.join(self.out, "version.txt"), "-sigfile", self.signature())
        self.assertEqual(found.returncode, 0)

    def test_a_version_file_naming_another_package_is_refused(self):
        self.assertEqual(self.sign(self.digest).returncode, 0)
        self.assertNotEqual(self.sign("0" * len(self.digest)).returncode, 0)
        self.assertFalse(os.path.exists(self.signature()))

    def test_a_key_inside_the_repository_is_refused(self):
        outside = self.key
        for inside in ("stand-in.pem", "deep/er/stand-in.pem"):
            path = os.path.join(SCRATCH, "repository", inside)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            shutil.copy(outside, path)
            link = os.path.join(SCRATCH, f"link-{os.path.basename(os.path.dirname(path))}.pem")
            os.symlink(os.path.abspath(path), link)
            for self.key in (path, link):
                found = self.sign(self.digest)
                self.assertNotEqual(found.returncode, 0, self.key)
                self.assertIn("inside the repository", found.stderr)
                self.assertFalse(os.path.exists(self.signature()))

    def test_a_key_that_is_not_the_trusted_one_is_refused(self):
        self.public = PUBLIC
        self.assertNotEqual(self.sign(self.digest).returncode, 0)
        self.assertFalse(os.path.exists(self.signature()))
        self.assertFalse(os.path.exists(self.signature() + ".part"))


def plain_env(**extra):
    """The environment without what changes a build, git or make."""
    cargo = ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_PROFILE_RELEASE_")
    compiler = ("RUSTUP_TOOLCHAIN", "RUSTC", "CARGO_BUILD_RUSTC")
    ambient = ("GIT_", "MAKE", "CI", "GNUMAKEFLAGS", "MFLAGS", "RELEASE_REPO", *cargo, *compiler)
    return {**{name: value for name, value in os.environ.items() if not name.startswith(ambient)}, **extra}


def recipe(target):
    """The commands `make target` would run, none of them run."""
    command = ["make", "--no-print-directory", "-C", os.path.join(HERE, ".."), "-n", target]
    found = subprocess.run(command, env=plain_env(), capture_output=True, text=True, check=True)
    return found.stdout.splitlines()


class ReleaseTree(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(REPO, ignore_errors=True)
        os.makedirs(REPO)
        self.addCleanup(shutil.rmtree, REPO, True)
        self.git("init", "-q")
        self.write(".gitignore", "/target\n/out\n__pycache__/\n.DS_Store\n*.log\n")
        self.write("code.rs", "one\n")
        self.git("add", ".")
        self.commit()

    def git(self, *args):
        identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        command = ["git", "-C", REPO, *identity, *args]
        return subprocess.run(command, capture_output=True, check=True, text=True, env=plain_env()).stdout.strip()

    def commit(self):
        self.git("commit", "-q", "--allow-empty", "-m", "test: a commit")

    def write(self, name, text):
        path = os.path.join(REPO, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)

    def run_tool(self, tool, **extra):
        env = plain_env(DEVKITARM=REPO, DEVKITPRO=REPO, **extra)
        return subprocess.run(["sh", tool, "1.2.3"], cwd=REPO, env=env, capture_output=True, text=True, check=False)

    def assert_refused(self, reason, **extra):
        found = self.run_tool(TREE, **extra)
        self.assertNotEqual(found.returncode, 0)
        self.assertIn(reason, found.stderr)

    def record(self, **extra):
        lines = self.run_tool(RECORD, **extra).stdout.splitlines()
        return dict(line.split("\t", 1) for line in lines)

    def test_the_clean_tag_of_the_version_passes(self):
        self.git("tag", "v1.2.3")
        for left in ("target/release/app.elf", "out/kgb.cia", "tools/__pycache__/a.pyc", "tools/.DS_Store"):
            self.write(left, "built")
        found = self.run_tool(TREE)
        self.assertEqual(found.returncode, 0, found.stderr)

    def test_an_annotated_tag_passes_too(self):
        self.git("tag", "-a", "-m", "a release", "v1.2.3")
        self.assertEqual(self.run_tool(TREE).returncode, 0)

    def test_a_commit_without_the_versions_tag_is_refused(self):
        self.assert_refused("v1.2.3")
        self.git("tag", "v1.2.4")
        self.assert_refused("v1.2.3")
        self.git("tag", "v1.2.3")
        self.commit()
        self.assert_refused("v1.2.3")

    def test_a_changed_tree_is_refused(self):
        self.git("tag", "v1.2.3")
        self.write("code.rs", "two\n")
        self.assert_refused("code.rs")
        self.git("add", "code.rs")
        self.assert_refused("code.rs")

    def test_an_untracked_file_is_refused_ignored_or_not(self):
        self.git("tag", "v1.2.3")
        for name in ("notes.txt", "build.log", "server/target/a.rs"):
            self.write(name, "loose")
            self.assert_refused(name.split("/")[0])
            os.remove(os.path.join(REPO, name))

    def test_flags_from_the_shell_are_refused(self):
        self.git("tag", "v1.2.3")
        for name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
            self.assert_refused("RUSTFLAGS", **{name: "-Copt-level=0"})

    def test_another_build_folder_or_profile_from_the_shell_is_refused(self):
        self.git("tag", "v1.2.3")
        names = ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_PROFILE_RELEASE_LTO", "CARGO_PROFILE_RELEASE_OPT_LEVEL")
        for name in names:
            self.assert_refused(name, **{name: "1"})
        self.assertEqual(self.run_tool(TREE, CARGO_PROFILE_DEV_LTO="1", CARGO_BUILD_JOBS="4").returncode, 0)

    def test_another_compiler_from_the_shell_is_refused(self):
        self.git("tag", "v1.2.3")
        for name in ("RUSTUP_TOOLCHAIN", "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC"):
            self.assert_refused(name, **{name: "other"})

    def test_the_record_names_the_tag_the_tree_and_the_builder(self):
        self.assertEqual(self.record()["tag"], "none")
        self.git("tag", "v1.2.3")
        record = self.record()
        self.assertEqual(record["tag"], "v1.2.3")
        self.assertEqual(record["commit"], self.git("rev-parse", "HEAD"))
        self.assertEqual(record["tree"], self.git("rev-parse", "HEAD^{tree}"))
        self.assertEqual(record["built by"], "local")
        self.assertEqual(self.record(CI="true")["built by"], "ci")
        self.write("notes.txt", "loose")
        self.assertTrue(self.record()["commit"].endswith(" with changes"))

    def test_signing_ends_with_a_check_of_the_signed_package(self):
        steps = recipe("sign")
        signed = next(at for at, step in enumerate(steps) if "tools/sign.sh" in step)
        checked = [at for at, step in enumerate(steps) if "check_package.py" in step and "--require-sig" in step]
        self.assertTrue(checked and checked[0] > signed, steps)

    def test_the_old_program_goes_before_a_build(self):
        steps = recipe("elf")
        self.assertRegex(steps[0], r"^rm -f target/\S+/app\.elf$")
        self.assertIn("cargo 3ds build", steps[1])

    def test_both_checks_of_the_program_ask_for_the_version(self):
        for target in ("verify-elf", "verify-package"):
            checks = "\n".join(recipe(target)).replace("\\\n", " ").splitlines()
            asked = [step for step in checks if "check_binary.py" in step]
            self.assertTrue(asked and all(re.search(r"--version \d+\.\d+\.\d+", step) for step in asked), checks)

    def test_dist_checks_the_tree_before_it_builds(self):
        self.assertIn("tools/release-tree.sh", recipe("dist")[0])

    def make_cargo_stub(self):
        stub_dir = os.path.join(REPO, "bin")
        os.makedirs(stub_dir, exist_ok=True)
        cargo = os.path.join(stub_dir, "cargo")
        with open(cargo, "w", encoding="utf-8") as file:
            file.write('#!/bin/sh\nprintf \'%s\\n\' "$*" >> "$CARGO_STUB_LOG"\n')
        os.chmod(cargo, 0o755)
        return stub_dir

    def run_make_qr(self, extra_args=(), extra_env=None):
        stub_dir = self.make_cargo_stub()
        log_path = os.path.join(REPO, "cargo.log")
        if os.path.exists(log_path):
            os.remove(log_path)
        out_dir = os.path.join(REPO, "qr-out")
        base_env = plain_env(**(extra_env or {}))
        base_env["PATH"] = stub_dir + os.pathsep + base_env.get("PATH", "")
        base_env["CARGO_STUB_LOG"] = log_path
        command = ["make", "--no-print-directory", "-C", os.path.join(HERE, ".."), "qr", f"OUT={out_dir}", *extra_args]
        result = subprocess.run(command, env=base_env, capture_output=True, text=True, check=False)
        logged = ""
        if os.path.exists(log_path):
            with open(log_path, encoding="utf-8") as file:
                logged = file.read()
        return result, logged

    def test_qr_recipe_generates_both_release_qr_pngs(self):
        command = [
            "make",
            "--no-print-directory",
            "-C",
            os.path.join(HERE, ".."),
            "-n",
            "qr",
            "RELEASE_REPO=sample/fork",
        ]
        found = subprocess.run(command, env=plain_env(), capture_output=True, text=True, check=True)
        joined = found.stdout.replace("\\\n", " ")
        self.assertIn("--example release_qr --", joined)
        self.assertNotIn("sample/fork", joined)
        self.assertRegex(
            joined, r'"https://github\.com/\$RELEASE_REPO/releases/download/v\d+\.\d+\.\d+/kgb\.cia"\s+out/kgb-cia-qr\.png'
        )
        self.assertRegex(
            joined,
            r'"https://github\.com/\$RELEASE_REPO/releases/download/v\d+\.\d+\.\d+/kgb\.3dsx"\s+out/kgb-3dsx-qr\.png',
        )

        cases = [
            ("default", (), None, "haritos90/kgb-3ds"),
            ("env", (), {"RELEASE_REPO": "sample/env-fork"}, "sample/env-fork"),
            ("cli", ("RELEASE_REPO=sample/cli-fork",), None, "sample/cli-fork"),
        ]
        for label, extra_args, extra_env, expected_repo in cases:
            result, logged = self.run_make_qr(extra_args=extra_args, extra_env=extra_env)
            self.assertEqual(result.returncode, 0, f"{label}: {result.stderr}")
            self.assertRegex(
                logged,
                rf"https://github\.com/{re.escape(expected_repo)}/releases/download/v\d+\.\d+\.\d+/kgb\.cia",
                label,
            )
            self.assertRegex(
                logged,
                rf"https://github\.com/{re.escape(expected_repo)}/releases/download/v\d+\.\d+\.\d+/kgb\.3dsx",
                label,
            )

    def test_qr_recipe_rejects_empty_and_malformed_release_repo(self):
        marker = os.path.join(REPO, "pwned")
        cases = [
            ("empty-cli", ("RELEASE_REPO=",), None),
            ("empty-env", (), {"RELEASE_REPO": ""}),
            ("inject-cli", ('RELEASE_REPO=a/b"; echo PWNED; "',), None),
            ("inject-env", (), {"RELEASE_REPO": 'a/b"; echo PWNED; "'}),
            ("touch-cli", (f'RELEASE_REPO=a/b"; touch "{marker}"; "',), None),
            ("touch-env", (), {"RELEASE_REPO": f'a/b"; touch "{marker}"; "'}),
            ("newline-env", (), {"RELEASE_REPO": "a/b\necho PWNED"}),
            ("trailing-nl-env", (), {"RELEASE_REPO": "a/b\n"}),
            ("subshell-env", (), {"RELEASE_REPO": "a/b$(echo PWNED)"}),
            ("backtick-env", (), {"RELEASE_REPO": "a/b`echo PWNED`"}),
            ("dotdot-env", (), {"RELEASE_REPO": "a/../b"}),
            ("dot-seg-env", (), {"RELEASE_REPO": "a/."}),
            ("extra-slash-env", (), {"RELEASE_REPO": "a/b/c"}),
            ("no-slash-env", (), {"RELEASE_REPO": "only-one"}),
            ("space-env", (), {"RELEASE_REPO": "a/b c"}),
        ]
        for label, extra_args, extra_env in cases:
            result, logged = self.run_make_qr(extra_args=extra_args, extra_env=extra_env)
            self.assertNotEqual(result.returncode, 0, label)
            self.assertIn("invalid RELEASE_REPO", result.stderr, label)
            self.assertEqual(result.stdout, "", label)
            self.assertNotIn("PWNED", result.stdout + result.stderr, label)
            self.assertEqual(logged, "", label)
            self.assertFalse(os.path.exists(marker), label)
