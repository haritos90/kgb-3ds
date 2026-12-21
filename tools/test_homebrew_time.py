"""Tests the signed time tools/homebrew.py writes into the hash file; no network.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import contextlib
import email.utils
import io
import json
import os
import shutil
import unittest

import homebrew
import homebrew_table
import homebrew_time

HERE = os.path.dirname(os.path.abspath(__file__))
SAMPLE = os.path.join(HERE, "fixtures", "sample.unistore")
NOW = 1795700000
HOUR = 3600
DAY = 86400
DIGEST = "ab" * 32
SCRATCH = os.path.join(HERE, "..", "target", "homebrew-time-unit")


def sample():
    with open(SAMPLE, encoding="utf-8") as file:
        return json.load(file)


def changed(store, version):
    """The store with its first app at `version`, so the table changes."""
    store["storeContent"][0]["info"]["version"] = version
    return store


class Scratch(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)

    def tearDown(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)

    def files(self):
        names = sorted(os.listdir(SCRATCH))
        return {name: homebrew_table.read(os.path.join(SCRATCH, name)) for name in names}


class Refusals(Scratch):
    def test_a_time_earlier_than_the_held_one_is_refused_and_nothing_is_written(self):
        homebrew.update(SCRATCH, sample(), NOW, clock=NOW)
        before = self.files()
        stuck = f"earlier than the signed time {NOW} .*stops every later table until a release changes what consoles accept"
        with self.assertRaisesRegex(homebrew_time.Refused, stuck):
            homebrew.update(SCRATCH, changed(sample(), "v9"), NOW - 1, clock=NOW - 1)
        self.assertEqual(self.files(), before)
        self.assertTrue(homebrew.update(SCRATCH, changed(sample(), "v9"), NOW, clock=NOW))

    def test_a_file_that_would_lose_the_held_line_is_refused(self):
        lined, bare = f"{DIGEST}\nsigned\t{NOW}\n", f"{DIGEST}\n"
        with self.assertRaisesRegex(homebrew_time.Refused, "lose the signed time"):
            homebrew_time.check_signable(lined, bare, NOW)
        for held in (None, bare):
            homebrew_time.check_signable(held, bare, NOW)
            homebrew_time.check_signable(held, lined, NOW)

    def test_a_time_more_than_an_hour_from_the_clock_is_refused_and_nothing_is_written(self):
        for clock in (NOW - HOUR - 1, NOW + HOUR + 1):
            with self.assertRaisesRegex(homebrew_time.Refused, "more than 3600 seconds"):
                homebrew.update(SCRATCH, sample(), NOW, clock=clock)
            self.assertEqual(self.files(), {})
        for clock in (NOW - HOUR, NOW + HOUR):
            self.assertTrue(homebrew.update(SCRATCH, sample(), NOW, clock=clock))
            shutil.rmtree(SCRATCH)
            os.makedirs(SCRATCH)

    def test_the_held_and_written_times_read_like_the_console_reads_them(self):
        self.assertEqual(homebrew_time.signed_time(f"{DIGEST}\nsigned\t{NOW}\n"), NOW)
        for text in (None, f"{DIGEST}\n", f"{DIGEST}\n\nsigned\t5\n", f"{DIGEST}\nsigned\t-5\n", f"{DIGEST}\nsigned 5\n"):
            self.assertIsNone(homebrew_time.signed_time(text), text)


class Renewal(Scratch):
    def held(self):
        return homebrew_table.read(os.path.join(SCRATCH, homebrew.HASH))

    def test_a_changed_table_renews_the_time_whatever_its_age(self):
        homebrew.update(SCRATCH, sample(), NOW, clock=NOW)
        self.assertTrue(homebrew.update(SCRATCH, changed(sample(), "v9"), NOW + DAY, clock=NOW + DAY))
        self.assertEqual(homebrew_time.signed_time(self.held()), NOW + DAY)

    def test_the_same_table_keeps_its_time_for_seven_days(self):
        homebrew.update(SCRATCH, sample(), NOW, clock=NOW)
        before = self.files()
        for late in (DAY, 6 * DAY, homebrew_time.RENEW_SECONDS):
            self.assertFalse(homebrew.update(SCRATCH, sample(), NOW + late, clock=NOW + late))
            self.assertEqual(self.files(), before)

    def test_the_same_table_renews_a_time_more_than_seven_days_old(self):
        homebrew.update(SCRATCH, sample(), NOW, clock=NOW)
        table, digest = self.files()[homebrew_table.TABLE], self.held().split("\n")[0]
        self.assertFalse(homebrew.update(SCRATCH, sample(), NOW + 8 * DAY, clock=NOW + 8 * DAY))
        self.assertEqual(self.files()[homebrew_table.TABLE], table)
        self.assertEqual(self.held(), f"{digest}\nsigned\t{NOW + 8 * DAY}\n")

    def test_a_hash_file_without_the_line_or_for_another_table_is_written_again(self):
        homebrew.update(SCRATCH, sample(), NOW, clock=NOW)
        digest = self.held().split("\n")[0]
        for held in (f"{digest}\n", f"{DIGEST}\nsigned\t{NOW}\n"):
            homebrew_table.write(os.path.join(SCRATCH, homebrew.HASH), held)
            self.assertFalse(homebrew.update(SCRATCH, sample(), NOW + DAY, clock=NOW + DAY))
            self.assertEqual(self.held(), f"{digest}\nsigned\t{NOW + DAY}\n")


class Command(Scratch):
    def run_tool(self, *more):
        said = io.StringIO()
        empty = os.path.join(SCRATCH, "none.tsv")
        arguments = ["--source", SAMPLE, "--out", os.path.join(SCRATCH, "out"), "--now", str(NOW)]
        arguments += ["--github", empty, "--sources", empty, "--ids", empty, *more]
        os.makedirs(os.path.join(SCRATCH, "out"), exist_ok=True)
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            code = homebrew.main(arguments)
        return code, said.getvalue()

    def written(self):
        return sorted(os.listdir(os.path.join(SCRATCH, "out")))

    def test_without_a_clock_the_tool_writes_nothing(self):
        code, said = self.run_tool()
        self.assertEqual((code, self.written()), (1, []))
        self.assertIn("--clock is needed", said)

    def test_the_clock_is_an_http_date(self):
        for wrong in ("", "yesterday", str(NOW), "Wed, 19 Nov 2026 12:00:00", "Wed, 19 Nov 2026 12:00:00 -0000"):
            code, said = self.run_tool("--clock", wrong)
            self.assertEqual((code, self.written()), (1, []), wrong)
            self.assertIn("not an HTTP date", said)
        code, said = self.run_tool("--clock", email.utils.formatdate(NOW + 2 * HOUR, usegmt=True))
        self.assertEqual((code, self.written()), (1, []))
        self.assertIn("more than 3600 seconds", said)
        code, _ = self.run_tool("--clock", email.utils.formatdate(NOW - 60, usegmt=True))
        self.assertEqual((code, self.written()), (0, sorted([homebrew_table.TABLE, homebrew.HASH])))
        digest = homebrew_table.read(os.path.join(SCRATCH, "out", homebrew.HASH))
        self.assertEqual(homebrew_time.signed_time(digest), NOW)


if __name__ == "__main__":
    unittest.main()
