"""Tests the web page's number formatter, server/web/numbers.js, under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PART = os.path.join(HERE, "..", "server", "web", "numbers.js")
NBSP = " "
DRIVER = """
const vm = require("node:vm");
const fs = require("node:fs");
const page = vm.runInNewContext(fs.readFileSync(process.argv[1], "utf8") + "; ({ useMarks, number, count })");
const written = JSON.parse(process.argv[2]).map(([marks, call, ...args]) => {
  if (marks) page.useMarks(marks);
  return call === "useMarks" ? page.useMarks(args[0]) : page[call](...args);
});
console.log(JSON.stringify(written));
"""


def run(steps):
    """Each step is (marks or None, call, arguments...); returns what they gave."""
    done = subprocess.run(
        ["node", "-e", DRIVER, PART, json.dumps(steps)], capture_output=True, text=True, check=True, timeout=60
    )
    return json.loads(done.stdout)


def marks(decimal, group):
    return {"decimal": decimal, "group": group}


class WebNumbers(unittest.TestCase):
    def test_the_english_marks_group_from_a_thousand(self):
        counts = [999, 1000, 1240, 999999, 1234567]
        got = run([(None, "count", n) for n in counts])
        self.assertEqual(got, ["999", "1,000", "1,240", "999,999", "1,234,567"])

    def test_a_number_keeps_its_places_and_sign(self):
        got = run([
            (None, "number", 76.44, 1),
            (None, "number", 1023.96, 1),
            (None, "number", 12345.678, 2),
            (None, "number", 999.9, 1),
            (None, "number", -1234.5, 1),
            (None, "number", 2.4, 0),
        ])
        self.assertEqual(got, ["76.4", "1,024.0", "12,345.68", "999.9", "-1,234.5", "2"])

    def test_each_choice_of_marks_is_used(self):
        got = run([
            (marks(",", NBSP), "count", 1234567),
            (marks(",", NBSP), "number", 1234.5, 1),
            (marks(".", "’"), "number", 1234.5, 1),
            (marks(",", "."), "number", 1234.5, 1),
            (marks(".", ""), "count", 1234567),
        ])
        self.assertEqual(
            got, [f"1{NBSP}234{NBSP}567", f"1{NBSP}234,5", "1’234.5", "1.234,5", "1234567"]
        )

    def test_new_marks_are_reported_only_when_they_differ(self):
        got = run([
            (None, "useMarks", marks(".", ",")),
            (None, "useMarks", marks(",", "")),
            (None, "useMarks", marks(",", "")),
            (None, "useMarks", None),
            (None, "count", 12345),
        ])
        self.assertEqual(got, [False, True, False, False, "12345"])


if __name__ == "__main__":
    unittest.main()
