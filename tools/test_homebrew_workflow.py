"""Runs the homebrew workflow's own shell lines with stand-in commands; no network.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import shutil
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WORKFLOW = os.path.join(HERE, "..", ".github", "workflows", "homebrew.yml")
SCRATCH = os.path.join(HERE, "..", "target", "homebrew-workflow-unit")
BIN = os.path.join(SCRATCH, "bin")
STEP_INDENT = " " * 10
DATE = "Fri, 18 Dec 2026 06:00:00 GMT"
DIGEST = "ab" * 32
# Like curl: with -f, a refused answer fails.
CURL = """#!/bin/sh
for arg in "$@"; do case "$arg" in --*) ;; -*f*) fails=1 ;; esac; done
[ -z "$CURL_EXIT" ] || exit "$CURL_EXIT"
status=$(head -n 1 "$ANSWER" | tr -d '\\r' | cut -d ' ' -f 2)
[ -n "$fails" ] && [ "$status" -ge 400 ] && exit 22
cat "$ANSWER"
"""
PYTHON = """#!/bin/sh
printf '%s\\0' "$@" > "$ARGUMENTS"
"""


def step(name):
    """The shell lines of the workflow step called `name`."""
    with open(WORKFLOW, encoding="utf-8") as file:
        lines = file.read().split("\n")
    at = lines.index(f"      - name: {name}")
    at = next(index for index in range(at, len(lines)) if lines[index].strip() == "run: |") + 1
    body = []
    for line in lines[at:]:
        if line and not line.startswith(STEP_INDENT):
            break
        body.append(line.removeprefix(STEP_INDENT))
    return "\n".join(body)


def run_step(name, cwd, **env):
    """The step's lines under bash -e, as the runner runs them."""
    command = ["bash", "--noprofile", "--norc", "-e", "-c", step(name)]
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    environment.update(env, PATH=BIN + os.pathsep + os.environ["PATH"])
    return subprocess.run(command, cwd=cwd, env=environment, capture_output=True, text=True, check=False)


class Scratch(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(BIN)
        self.addCleanup(shutil.rmtree, SCRATCH, True)

    def stand_in(self, name, text):
        path = os.path.join(BIN, name)
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)
        os.chmod(path, 0o755)


class Clock(Scratch):
    def setUp(self):
        super().setUp()
        self.stand_in("curl", CURL)
        self.stand_in("python3", PYTHON)

    def clock_raw(self, raw, exit=""):
        """The --clock the build step gives the tool for a raw curl answer, or the step's failure."""
        answer, arguments = os.path.join(SCRATCH, "answer"), os.path.join(SCRATCH, "arguments")
        with open(answer, "w", encoding="utf-8", newline="") as file:
            file.write(raw)
        ran = run_step("Build the table from Universal-DB", SCRATCH, ANSWER=answer, ARGUMENTS=arguments, CURL_EXIT=exit)
        if ran.returncode:
            return ran.returncode
        with open(arguments, encoding="utf-8") as file:
            given = file.read().split("\0")[:-1]
        self.assertEqual(given[:6], ["-I", "-B", "tools/homebrew.py", "--out", "data", "--history"])
        self.assertEqual(given[6], "--clock")
        return given[7]

    def clock(self, *headers, status="HTTP/2 200", exit=""):
        """The --clock the build step gives the tool for this answer, or the step's failure."""
        return self.clock_raw("\r\n".join([status, *headers, "", ""]), exit=exit)

    def test_any_answer_gives_its_date(self):
        self.assertEqual(self.clock(f"date: {DATE}", "content-type: application/json"), DATE)
        refused = ("x-ratelimit-remaining: 0", f"date: {DATE}")
        self.assertEqual(self.clock(*refused, status="HTTP/2 403"), DATE)

    def test_the_name_is_read_in_any_case_and_only_the_first_date_counts(self):
        for header in (f"Date: {DATE}", f"date: {DATE}", f"DATE: {DATE}", f"date:{DATE}", f"Date:\t {DATE}"):
            self.assertEqual(self.clock(header, status="HTTP/1.1 200 OK"), DATE, header)
        self.assertEqual(self.clock("x-date: Mon, 01 Jan 2024 00:00:00 GMT", f"Date: {DATE}", "Date: later"), DATE)

    def test_two_header_blocks_take_the_last_blocks_date(self):
        first = "HTTP/1.1 301 Moved\r\nDate: Thu, 01 Jan 2099 00:00:00 GMT\r\nLocation: /x\r\n\r\n"
        second = f"HTTP/2 200\r\ndate: {DATE}\r\n\r\n"
        self.assertEqual(self.clock_raw(first + second), DATE)
        proxy = "HTTP/1.1 200 Connection established\r\n\r\n"
        self.assertEqual(self.clock_raw(proxy + second), DATE)
        undated = "HTTP/2 200\r\ncontent-type: application/json\r\n\r\n"
        self.assertEqual(self.clock_raw(first + undated), "")

    def test_an_answer_without_a_date_gives_an_empty_clock(self):
        self.assertEqual(self.clock("content-type: application/json"), "")

    def test_no_answer_at_all_ends_the_step_before_the_tool(self):
        self.assertEqual(self.clock(f"date: {DATE}", exit="6"), 6)
        self.assertFalse(os.path.exists(os.path.join(SCRATCH, "arguments")))



def openssl(*args):
    return subprocess.run(["openssl", *args], capture_output=True, check=False)


def has_ed25519():
    try:
        return openssl("genpkey", "-algorithm", "ed25519").returncode == 0
    except OSError:
        return False


@unittest.skipUnless(has_ed25519(), "openssl without Ed25519")
class Signing(Scratch):
    def setUp(self):
        super().setUp()
        self.data = os.path.join(SCRATCH, "data")
        self.temp = os.path.join(SCRATCH, "temp")
        os.makedirs(self.data)
        os.makedirs(self.temp)
        self.key = os.path.join(SCRATCH, "stand-in.pem")
        openssl("genpkey", "-algorithm", "ed25519", "-out", self.key)
        self.git("init", "-q")

    def git(self, *args):
        settings = ["-c", "user.name=Table", "-c", "user.email=table@example.org", "-c", "commit.gpgsign=false"]
        environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        subprocess.run(["git", "-C", self.data, *settings, *args], env=environment, check=True)

    def hash_file(self, text):
        with open(os.path.join(self.data, "homebrew.sha256"), "w", encoding="utf-8") as file:
            file.write(text)

    def held(self, text):
        self.hash_file(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "table")

    def sign(self, key=True):
        with open(self.key, encoding="ascii") as file:
            pem = file.read() if key else ""
        return run_step("Sign the table's hash and the run's time", SCRATCH, SIGNING_KEY=pem, RUNNER_TEMP=self.temp)

    def signature(self):
        return os.path.join(self.data, "homebrew.sha256.sig")

    def test_a_file_that_keeps_the_line_is_signed(self):
        self.held(f"{DIGEST}\nsigned\t5\n")
        self.hash_file(f"{DIGEST}\nsigned\t6\n")
        self.assertEqual(self.sign().returncode, 0)
        args = ["pkeyutl", "-verify", "-inkey", self.key, "-rawin", "-in", os.path.join(self.data, "homebrew.sha256")]
        self.assertEqual(openssl(*args, "-sigfile", self.signature()).returncode, 0)
        self.assertEqual(os.listdir(self.temp), [])

    def test_a_file_that_lost_the_line_the_branch_holds_is_not_signed(self):
        self.held(f"{DIGEST}\nsigned\t5\n")
        self.hash_file(f"{DIGEST}\n")
        ran = self.sign()
        self.assertEqual(ran.returncode, 1)
        self.assertIn("lost the signed time line the data branch holds", ran.stdout)
        self.assertFalse(os.path.exists(self.signature()))
        self.assertEqual(os.listdir(self.temp), [])

    def test_a_file_without_the_line_is_signed_while_the_branch_has_none(self):
        self.hash_file(f"{DIGEST}\n")
        self.assertEqual(self.sign().returncode, 0, "no commit yet")
        self.held(f"{DIGEST}\n")
        os.remove(self.signature())
        self.assertEqual(self.sign().returncode, 0, "a file from before the line")
        self.assertTrue(os.path.exists(self.signature()))

    def test_a_malformed_time_line_is_not_signed(self):
        self.held(f"{DIGEST}\nsigned\t5\n")
        for bad in ("signed\t", "signed\tabc", "signed\t-5", "signed\t5 later"):
            self.hash_file(f"{DIGEST}\n{bad}\n")
            ran = self.sign()
            self.assertEqual(ran.returncode, 1, bad)
            self.assertIn("lost the signed time line the data branch holds", ran.stdout)
            self.assertFalse(os.path.exists(self.signature()), bad)
            self.assertEqual(os.listdir(self.temp), [])

    def test_an_unreadable_held_file_ends_the_step_without_signing(self):
        self.held(f"{DIGEST}\nsigned\t5\n")
        self.hash_file(f"{DIGEST}\n")
        os.remove(os.path.join(self.data, ".git", "HEAD"))
        ran = self.sign()
        self.assertNotEqual(ran.returncode, 0)
        self.assertFalse(os.path.exists(self.signature()))
        self.assertEqual(os.listdir(self.temp), [])
        shutil.rmtree(os.path.join(self.data, ".git"))
        ran = self.sign()
        self.assertNotEqual(ran.returncode, 0)
        self.assertFalse(os.path.exists(self.signature()))
        self.assertEqual(os.listdir(self.temp), [])

    def test_without_the_key_nothing_is_signed(self):
        self.hash_file(f"{DIGEST}\nsigned\t6\n")
        ran = self.sign(key=False)
        self.assertEqual(ran.returncode, 1)
        self.assertIn("KGB_SIGNING_KEY secret is missing", ran.stdout)
        self.assertFalse(os.path.exists(self.signature()))


if __name__ == "__main__":
    unittest.main()
