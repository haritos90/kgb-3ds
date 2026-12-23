"""Tests how the pages join a failure's cause and advice: one capital, names as they are written.

Runs `failed` of server/web/index/base.js and server/web/speed/measure.js with server/web/numbers.js under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import csv
import json
import os
import re
import subprocess
import unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
PAGES = ["index/base.js", "speed/measure.js"]
DRIVER = """
const vm = require("node:vm");
const [script, calls] = process.argv.slice(1);
const page = vm.runInNewContext(script + "; ({ onward, failed })");
const line = ([name, ...args]) => (name === "failed" ? page.failed(...args).message : page.onward(...args));
console.log(JSON.stringify(JSON.parse(calls).map(line)));
"""


def read(*path):
    with open(os.path.join(ROOT, *path), encoding="utf-8") as file:
        return file.read()


def run(part, calls):
    failed = re.search(r"^function failed\(.*?^}$", read("server", "web", part), re.MULTILINE | re.DOTALL).group()
    script = read("server", "web", "numbers.js") + failed
    done = subprocess.run(
        ["node", "-e", DRIVER, script, json.dumps(calls)], capture_output=True, text=True, check=True, timeout=60
    )
    return json.loads(done.stdout)


def rows(*path):
    return list(csv.DictReader(read(*path).splitlines(), delimiter="\t", quoting=csv.QUOTE_NONE))


def capital(text):
    """`text` as the pages' tables hold it: raised unless a file's or a site's name opens it."""
    word = text.split(" ")[0].rstrip(".")
    return text if any(mark in word for mark in "._/") else text[:1].upper() + text[1:]


class WebCapitals(unittest.TestCase):
    def test_a_text_that_goes_on_a_line_keeps_only_a_names_capitals(self):
        texts = {
            "Save it there first": "save it there first",
            "Enter the NAND PIN": "enter the NAND PIN",
            "NAND access off": "NAND access off",
            "Wi-Fi off": "Wi-Fi off",
            "GitHub answered an error": "GitHub answered an error",
            "settings.ini out": "settings.ini out",
            "Cancelled": "cancelled",
            "": "",
        }
        self.assertEqual(run(PAGES[0], [["onward", text] for text in texts]), list(texts.values()))

    def test_both_pages_write_every_failure_as_the_table_words_it(self):
        words = {row["key"]: row["en"] for row in rows("lang", "translations.tsv")}
        failures = [(words[row["message"]], words[row["fix"]]) for row in rows("server", "failures.tsv") if row["fix"]]
        self.assertGreater(len(failures), 100)
        calls = [["failed", [capital(cause), capital(fix)], "rc 1"] for cause, fix in failures]
        wanted = [f"{capital(cause)}, {fix} (rc 1)" for cause, fix in failures]
        for part in PAGES:
            self.assertEqual(run(part, calls), wanted, part)


if __name__ == "__main__":
    unittest.main()
