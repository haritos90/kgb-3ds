"""Tests the web page's time formatter, server/web/index/moments.js, under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PART = os.path.join(HERE, "..", "server", "web", "index", "moments.js")
MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
TEXTS = {
    **{f"month_{name.lower()}": name for name in MONTHS},
    "time_am": "{1} AM",
    "time_pm": "{1} PM",
    "time_moment": "{1}, {2}",
    "time_moment_tight": "{1} {2}",
}
DRIVER = """
const vm = require("node:vm");
const fs = require("node:fs");
const [part, texts, steps] = process.argv.slice(1).map((arg, at) => (at ? JSON.parse(arg) : arg));
const context = {
  T: texts,
  fill: (text, ...values) => text.replace(/\\{(\\d*)\\}/g, (_, n) => values[n - 1]),
};
vm.createContext(context);
const page = vm.runInContext(fs.readFileSync(part, "utf8") + "; ({ useShape, stamp })", context);
const joints = { moment: texts.time_moment, tight: texts.time_moment_tight };
console.log(JSON.stringify(steps.map(([call, ...args]) => {
  if (call === "useShape") return page.useShape({ date: args[0], time: args[1] });
  return page.stamp(args[0], joints[args[1]]);
})));
"""
# 2001-09-09 01:46:40, 2000-02-29 13:00:00 and 1971-01-01 00:00:00, as seconds.
MORNING, AFTERNOON, MIDNIGHT = 1_000_000_000, 951_782_400 + 13 * 3600, 365 * 86400


def run(steps):
    """Each step is ("useShape", date, time) or ("stamp", seconds, joint); returns what they gave."""
    done = subprocess.run(
        ["node", "-e", DRIVER, PART, json.dumps(TEXTS), json.dumps(steps)],
        capture_output=True,
        text=True,
        check=True,
        timeout=60,
    )
    return json.loads(done.stdout)


def written(date, time, *stamps):
    got = run([("useShape", date, time), *[("stamp", seconds, joint) for seconds, joint in stamps]])
    return got[1:]


class WebMoments(unittest.TestCase):
    def test_the_first_patterns_are_the_consoles_defaults(self):
        self.assertEqual(run([("stamp", MORNING, "moment")]), ["09/09/2001, 01:46"])

    def test_each_date_pattern_is_written_as_the_console_writes_it(self):
        patterns = ["MM/DD/YYYY", "MMM DD, YYYY", "DD/MM/YYYY", "DD MMM YYYY", "DD.MM.YYYY", "YYYY-MM-DD"]
        got = [written(date, "HH:MM", (MORNING, "tight"))[0] for date in patterns]
        self.assertEqual(
            got,
            [
                "09/09/2001 01:46",
                "Sep 09, 2001 01:46",
                "09/09/2001 01:46",
                "09 Sep 2001 01:46",
                "09.09.2001 01:46",
                "2001-09-09 01:46",
            ],
        )

    def test_each_time_pattern_is_written_as_the_console_writes_it(self):
        patterns = ["HH:MM", "HH:MM:SS", "h:MM AM", "h:MM:SS AM"]
        got = [written("YYYY-MM-DD", time, (MORNING, "moment"))[0] for time in patterns]
        self.assertEqual(
            got,
            ["2001-09-09, 01:46", "2001-09-09, 01:46:40", "2001-09-09, 1:46 AM", "2001-09-09, 1:46:40 AM"],
        )

    def test_a_twelve_hour_clock_has_no_hour_zero(self):
        got = written("YYYY-MM-DD", "h:MM AM", (MIDNIGHT, "tight"), (AFTERNOON, "tight"))
        self.assertEqual(got, ["1971-01-01 12:00 AM", "2000-02-29 1:00 PM"])

    def test_a_time_reads_as_its_fields_in_every_zone(self):
        got = written("YYYY-MM-DD", "HH:MM", (AFTERNOON, "moment"))
        self.assertEqual(got, ["2000-02-29, 13:00"])

    def test_a_missing_time_is_empty_and_new_patterns_are_reported_once(self):
        got = run(
            [
                ("stamp", None, "moment"),
                ("useShape", "MM/DD/YYYY", "HH:MM"),
                ("useShape", "YYYY-MM-DD", "HH:MM"),
                ("useShape", "YYYY-MM-DD", "HH:MM"),
            ]
        )
        self.assertEqual(got, ["", False, True, False])


if __name__ == "__main__":
    unittest.main()
