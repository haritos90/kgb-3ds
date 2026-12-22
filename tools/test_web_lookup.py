"""Tests the user's own lookup links, server/web/index/lookup.js, under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PART = os.path.join(HERE, "..", "server", "web", "index", "lookup.js")
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [part, steps, kept] = process.argv.slice(1).map((arg, at) => (at ? JSON.parse(arg) : arg));
const storage = { ...kept };
const context = {
  T: new Proxy({}, { get: (_, key) => String(key) }), URL, clicks: {}, addEventListener() {}, count: String,
  parsed: (text) => { try { return JSON.parse(text) || {}; } catch { return {}; } },
  stored: (read) => { try { return read(); } catch { return null; } },
  localStorage: { getItem: (key) => storage[key] ?? null, setItem: (key, value) => { if (storage.full) throw Error("full"); storage[key] = value; } },
  fill: (text, ...values) => [text, ...values].join(" "), icon: () => "", esc: (text) => String(text).replace(/[&<>"']/g, (c) => "&#" + c.charCodeAt(0) + ";"),
};
vm.createContext(context);
const page = vm.runInContext(fs.readFileSync(part, "utf8") + "; ({ cleanName, lookupFill, lookupFault, lookupRead, lookups, lookupKeep, lookupLinks, lookupHtml })", context);
console.log(JSON.stringify(steps.map(([call, ...args]) => page[call](...args) ?? null)));
"""
GAME = {
    "id": "0004000000A10500",
    "name": "The Harbor-Light: Second Voyage",
    "publisher": "Kettle & Pike",
    "year": 2016,
    "region": "EUR",
    "product": "CTR-P-HLSP",
}
SITE = "http://192.168.1.30"


def run(*steps, kept=None):
    """Each step is (function, argument...); returns what each gave."""
    done = subprocess.run(
        ["node", "-e", DRIVER, PART, json.dumps(steps), json.dumps(kept or {})], capture_output=True, text=True, check=False, timeout=60
    )
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


def template(address, label="Notes", system=""):
    return {"label": label, "address": address, "system": system}


class Filling(unittest.TestCase):
    def test_each_token_is_filled_and_encoded(self):
        tokens = {
            "title_id": "0004000000A10500",
            "product": "CTR-P-HLSP",
            "code": "HLSP",
            "name": "The%20Harbor-Light%3A%20Second%20Voyage",
            "name_clean": "Harbor%20Light%20Second%20Voyage",
            "publisher": "Kettle%20%26%20Pike",
            "year": "2016",
            "system": "3ds",
            "region": "EUR",
        }
        filled = run(*(("lookupFill", f"{SITE}/?q={{{token}}}", GAME) for token in tokens))
        self.assertEqual(filled, [f"{SITE}/?q={value}" for value in tokens.values()])

    def test_a_token_without_a_value_leaves_the_link_out(self):
        bare = {"id": "0004000000A1FF00", "name": "Glass Meadow Diary", "publisher": "", "year": None, "region": None, "product": ""}
        lacking = ["publisher", "year", "region", "product", "code", "crc"]
        self.assertEqual(run(*(("lookupFill", f"{SITE}/{{{token}}}/x", bare) for token in lacking)), [None] * len(lacking))
        self.assertEqual(run(("lookupFill", f"{SITE}/{{crc}}", GAME), ("lookupFill", f"{SITE}/{{name}}", {**GAME, "crc": "0A1B2C3D"})), [None, f"{SITE}/The%20Harbor-Light%3A%20Second%20Voyage"])
        # A row of another system may bring its checksum.
        self.assertEqual(run(("lookupFill", f"{SITE}/{{system}}/{{crc}}", {"system": "nes", "crc": "0A1B2C3D"})), [f"{SITE}/nes/0A1B2C3D"])

    def test_a_value_cannot_change_the_address(self):
        [filled] = run(("lookupFill", f"{SITE}/find?q={{name}}&x=1", {"name": 'A&b=c#d/../"><script>'}))
        self.assertEqual(filled, f"{SITE}/find?q=A%26b%3Dc%23d%2F..%2F%22%3E%3Cscript%3E&x=1")

    def test_a_name_is_cleaned_for_search_forms(self):
        names = {
            "The Harbor-Light: Second Voyage": "Harbor Light Second Voyage",
            "A Paper Moon": "Paper Moon",
            "An Orchard - Again": "Orchard Again",
            "Theatre: Night": "Theatre Night",
            "Lantern Quest": "Lantern Quest",
            "Another The": "Another The",
            " : - ": "",
        }
        self.assertEqual(run(*(("cleanName", name) for name in names)), list(names.values()))


class Checking(unittest.TestCase):
    def test_good_templates_pass(self):
        good = [f"{SITE}/{{code}}", "HTTP://192.168.1.30", "https://192.168.1.30/a?b={name_clean}#c", f"{SITE}/{{crc}}"]
        self.assertEqual(run(*(("lookupFault", template(address)) for address in good)), [""] * len(good))

    def test_the_address_starts_as_a_web_address(self):
        bad = ["", "192.168.1.30/x", "javascript:alert(1)", "data:text/html,x", "file:///x", "//192.168.1.30/", "http:/192.168.1.30", "{name}", " http"]
        self.assertEqual(run(*(("lookupFault", template(address)) for address in bad)), ["web_lookup_scheme"] * len(bad))

    def test_each_fault_is_named(self):
        faults = run(
            ("lookupFault", template(SITE, "")),
            ("lookupFault", template(SITE, "x" * 41)),
            ("lookupFault", template(SITE + "/" + "x" * 500)),
            ("lookupFault", template(SITE + "/{serial}")),
            ("lookupFault", template(SITE + "/{name")),
            ("lookupFault", template(SITE + "/name}")),
            ("lookupFault", template(SITE + "/{toString}")),
            ("lookupFault", template(SITE + "/{}")),
            ("lookupFault", template("https://")),
            ("lookupFault", template(SITE + "/a b")),
        )
        self.assertEqual(
            faults,
            [
                "web_lookup_unlabelled",
                "web_lookup_long web_lookup_label 40",
                "web_lookup_long gauge_address 500",
                "web_lookup_unknown {serial}",
                "web_lookup_unknown {name",
                "web_lookup_unknown }",
                "web_lookup_unknown {toString}",
                "web_lookup_unknown {}",
                "web_lookup_invalid",
                "web_lookup_invalid",
            ],
        )


class Keeping(unittest.TestCase):
    def test_a_new_browser_has_none(self):
        self.assertEqual(run(("lookups",), ("lookupHtml", GAME)), [[], ""])

    def test_what_is_kept_reads_back_in_order(self):
        two = [template(f"{SITE}/{{code}}", "Shelf", "3ds"), template(f"{SITE}/{{name}}")]
        self.assertEqual(run(("lookupKeep", two), ("lookups",)), [True, two])
        self.assertEqual(run(("lookupKeep", two), ("lookups",), kept={"full": "1"}), [None, []])

    def test_anything_else_in_storage_is_left_out(self):
        for text in ["", "{", "5", "null", '{"label":"x"}', '"x"']:
            self.assertEqual(run(("lookupRead", text)), [[]])
        good = template(SITE)
        kept = [good, None, 5, {"label": "x"}, template("javascript:alert(1)"), template(SITE, "x", "other"), {**good, "system": None}]
        self.assertEqual(run(("lookupRead", json.dumps(kept))), [[good, good]])
        self.assertEqual(len(run(("lookupRead", json.dumps([good] * 30)))[0]), 20)

    def test_links_show_for_their_system_when_filled(self):
        three = [template(f"{SITE}/{{code}}", "Shelf", "3ds"), template(f"{SITE}/{{crc}}", "Sum"), template(f"{SITE}/{{name_clean}}", "Notes <b>")]
        links, other, html = run(
            ("lookupLinks", three, GAME), ("lookupLinks", three, {"system": "nes", "name": "Moon", "crc": "0A"}), ("lookupHtml", GAME),
            kept={"lookups": json.dumps(three)},
        )
        self.assertEqual(links, [["Shelf", f"{SITE}/HLSP"], ["Notes <b>", f"{SITE}/Harbor%20Light%20Second%20Voyage"]])
        self.assertEqual(other, [["Sum", f"{SITE}/0A"], ["Notes <b>", f"{SITE}/Moon"]])
        self.assertEqual(html.count('target="_blank" rel="noopener noreferrer"'), 2)
        self.assertNotIn("<b>", html)


if __name__ == "__main__":
    unittest.main()
