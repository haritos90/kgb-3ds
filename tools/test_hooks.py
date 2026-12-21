"""Tests tools/hooks/pre-push in a scratch repository with a stand-in make.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import shutil
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
HOOK = os.path.join(HERE, "hooks", "pre-push")
SCRATCH = os.path.join(HERE, "..", "target", "hooks-tool-unit")
REPO = os.path.join(SCRATCH, "repo")
BIN = os.path.join(SCRATCH, "bin")
MARK = os.path.join(SCRATCH, "make-ran")
ZERO = "0" * 40
GOOD = "fix(dav): keep locks on rename"


def detached_env():
    """The environment without what points git at another repository."""
    return {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}


class PrePush(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(REPO)
        os.makedirs(BIN)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        with open(os.path.join(BIN, "make"), "w", encoding="utf-8") as file:
            file.write(f'#!/bin/sh\necho "$@" > "{MARK}"\n')
        os.chmod(os.path.join(BIN, "make"), 0o755)
        self.git("init", "-q")

    def git(self, *args):
        command = ["git", "-C", REPO, *args]
        found = subprocess.run(command, capture_output=True, check=True, text=True, env=detached_env())
        return found.stdout.strip()

    def commit(self, subject):
        identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        self.git(*identity, "commit", "-q", "--allow-empty", "-m", subject)
        return self.git("rev-parse", "HEAD")

    def push(self, line):
        env = dict(detached_env(), PATH=BIN + os.pathsep + os.environ["PATH"])
        env.pop("TOOLCHAIN_ENV", None)
        stdin = line + "\n"
        return subprocess.run(["sh", HOOK], input=stdin, cwd=REPO, env=env, capture_output=True, text=True, check=False)

    def test_conventional_subjects_reach_the_gate(self):
        head = self.commit(GOOD)
        self.assertEqual(self.push(f"refs/heads/main {head} refs/heads/main {ZERO}").returncode, 0)
        with open(MARK, encoding="utf-8") as file:
            self.assertEqual(file.read(), "check\n")

    def test_another_subject_stops_the_push_before_the_gate(self):
        self.commit(GOOD)
        head = self.commit("Update things")
        found = self.push(f"refs/heads/main {head} refs/heads/main {ZERO}")
        self.assertNotEqual(found.returncode, 0)
        self.assertIn("Update things", found.stderr)
        self.assertFalse(os.path.exists(MARK))

    def test_only_commits_the_remote_lacks_are_read(self):
        old = self.commit("Update things")
        head = self.commit(GOOD)
        self.assertEqual(self.push(f"refs/heads/main {head} refs/heads/main {old}").returncode, 0)

    def test_merges_and_deletions_pass(self):
        base = self.commit(GOOD)
        self.git("checkout", "-q", "-b", "side")
        self.commit(GOOD)
        self.git("checkout", "-q", "-")
        identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        self.git(*identity, "merge", "-q", "--no-ff", "--no-edit", "side")
        head = self.git("rev-parse", "HEAD")
        self.assertEqual(self.push(f"refs/heads/main {head} refs/heads/main {base}").returncode, 0)
        self.assertEqual(self.push(f"(delete) {ZERO} refs/heads/old {head}").returncode, 0)
