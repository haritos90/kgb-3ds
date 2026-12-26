"""Tests the thread library's waits and locks over calls that are only written down.

Builds `vendor/pthread-3ds` with the host's compiler and stand-ins for libctru and libc.
Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import shutil
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
FIXTURES = os.path.join(HERE, "fixtures", "condvar")
LIBRARY = os.path.join(ROOT, "vendor", "pthread-3ds", "src")
SCRATCH = os.path.join(ROOT, "target", "condvar-unit")
UNDER_TEST = ("cond.rs", "condvar.rs", "mutex.rs", "rwlock.rs")
# Each may use those before it.
STAND_INS = ("static_assertions", "libc", "ctru_sys")
# A wait that never ends fails here.
LIMIT_SECONDS = 120


class CondvarTests(unittest.TestCase):
    def _run(self, *args):
        # From the root, where the compiler's version is pinned.
        done = subprocess.run(args, cwd=ROOT, capture_output=True, text=True, timeout=LIMIT_SECONDS, check=False)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)

    def test_waits_and_locks_make_the_right_calls(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        for name in UNDER_TEST:
            with open(os.path.join(LIBRARY, name), encoding="utf-8") as file:
                text = file.read()
            # The host's own threads use functions of these names.
            with open(os.path.join(SCRATCH, name), "w", encoding="utf-8") as file:
                file.write(text.replace("#[no_mangle]", ""))
        shutil.copy(os.path.join(FIXTURES, "main.rs"), SCRATCH)
        program = os.path.join(SCRATCH, "main")
        rustc = ("rustc", "--edition", "2021", "--cap-lints", "allow", "-L", SCRATCH)
        externs = []
        for name in STAND_INS:
            source = os.path.join(FIXTURES, f"{name}.rs")
            self._run(*rustc, *externs, "--crate-type", "rlib", "--crate-name", name, "--out-dir", SCRATCH, source)
            externs += ["--extern", f"{name}={os.path.join(SCRATCH, f'lib{name}.rlib')}"]
        self._run(*rustc, *externs, "--test", "-o", program, os.path.join(SCRATCH, "main.rs"))
        self._run(program)


if __name__ == "__main__":
    unittest.main()
