"""Tests tools/credits.py with a hand-made crate graph; no cargo.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import shutil
import unittest

import credits

HERE = os.path.dirname(os.path.abspath(__file__))
SCRATCH = os.path.join(HERE, "..", "target", "credits-tool-unit")
BUILTINS = "MIT AND Apache-2.0 WITH LLVM-exception AND (MIT OR Apache-2.0)"


def node(name, *deps):
    """A resolve node; each dep is (name, kind), kind None for normal."""
    kinds = [{"pkg": dep, "dep_kinds": [{"kind": kind, "target": None}]} for dep, kind in deps]
    return {"id": name, "deps": kinds}


def graph():
    names = ["app", "server", "normal", "deep", "dev", "build"]
    packages = [{"id": name, "name": name, "version": "1.0.0"} for name in names]
    nodes = [
        node("app", ("server", None), ("normal", None), ("dev", "dev"), ("build", "build")),
        node("server", ("normal", None)),
        node("normal", ("deep", None)),
        node("deep"),
        node("dev"),
        node("build"),
    ]
    return {"packages": packages, "resolve": {"nodes": nodes}, "workspace_members": ["app", "server"]}


def crate(folder, licence, files=(), authors=()):
    """A package whose manifest sits in `folder`, which holds `files`."""
    os.makedirs(folder, exist_ok=True)
    for name, text in files:
        with open(os.path.join(folder, name), "w", encoding="utf-8") as file:
            file.write(text)
    manifest = os.path.join(folder, "Cargo.toml")
    open(manifest, "w", encoding="utf-8").close()
    name = os.path.basename(folder)
    package = {"id": name, "name": name, "version": "1.0.0", "license": licence}
    return dict(package, authors=list(authors), manifest_path=manifest)


class Expressions(unittest.TestCase):
    def test_either_licence_is_a_choice(self):
        self.assertEqual(credits.choices("MIT OR Apache-2.0"), [["MIT"], ["Apache-2.0"]])
        self.assertEqual(credits.choices("MIT/Apache-2.0"), [["MIT"], ["Apache-2.0"]])

    def test_both_licences_and_groups_multiply(self):
        both = ["MIT", "Apache-2.0 WITH LLVM-exception"]
        self.assertEqual(credits.choices(BUILTINS), [both + ["MIT"], both + ["Apache-2.0"]])

    def test_a_broken_expression_is_refused(self):
        for broken in ["", "MIT OR", "(MIT", "MIT)", "AND MIT", "MIT WITH"]:
            with self.assertRaises(ValueError, msg=broken):
                credits.choices(broken)

    def test_only_the_listed_licences_pass(self):
        self.assertTrue(credits.is_allowed("Unlicense OR MIT"))
        self.assertTrue(credits.is_allowed(BUILTINS))
        self.assertFalse(credits.is_allowed("GPL-3.0-only"))
        self.assertFalse(credits.is_allowed("MIT AND GPL-2.0-only"))

    def test_the_preferred_allowed_choice_is_followed(self):
        self.assertEqual(credits.chosen("Apache-2.0 OR MIT"), ["MIT"])
        self.assertEqual(credits.chosen("Unlicense OR Zlib"), ["Zlib"])
        self.assertEqual(credits.chosen(BUILTINS), ["MIT", "Apache-2.0 WITH LLVM-exception"])
        with self.assertRaises(ValueError):
            credits.chosen("GPL-3.0-only")


class Graph(unittest.TestCase):
    def test_normal_dependencies_are_linked_and_others_are_not(self):
        found = [package["name"] for package in credits.linked(graph(), ["app"])]
        self.assertEqual(found, ["app", "deep", "normal", "server"])

    def test_the_workspace_is_not_its_own_third_party(self):
        found = [package["name"] for package in credits.foreign(graph(), ["app"])]
        self.assertEqual(found, ["deep", "normal"])


class Texts(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)

    def test_the_text_of_the_followed_licence_and_every_notice(self):
        files = [("LICENSE-MIT", "mit\n"), ("LICENSE-APACHE", "apache\n"), ("NOTICE", "notice\n"), (".cargo-ok", "")]
        package = crate(os.path.join(SCRATCH, "dual"), "Apache-2.0 OR MIT", files)
        self.assertEqual(credits.texts(package, ""), ["mit\n", "notice\n"])

    def test_a_single_plain_file_covers_the_licence(self):
        package = crate(os.path.join(SCRATCH, "plain"), "BSD-3-Clause", [("LICENSE.md", "bsd\n\n"), (".cargo-ok", "")])
        self.assertEqual(credits.texts(package, ""), ["bsd\n"])

    def test_a_member_crate_takes_the_text_at_its_source_root(self):
        root = os.path.join(SCRATCH, "checkout")
        crate(root, "Zlib", [("LICENSE", "zlib\n"), (".cargo-ok", "")])
        package = crate(os.path.join(root, "member"), "Zlib")
        self.assertEqual(credits.texts(package, ""), ["zlib\n"])

    def test_a_crate_without_text_takes_the_kept_one_with_its_authors(self):
        package = crate(os.path.join(SCRATCH, "bare"), "MIT", [(".cargo-ok", "")], ["Ann <a@example.invalid>", "Bo"])
        found = credits.texts(package, "the {name} authors")
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("Copyright (c) Ann, Bo\n\nPermission is hereby granted"))
        package = crate(os.path.join(SCRATCH, "nameless"), "MIT", [(".cargo-ok", "")])
        found = credits.texts(package, "the {name} authors")
        self.assertTrue(found[0].startswith("Copyright (c) the nameless authors\n"))

    def test_a_crate_without_text_or_kept_one_is_refused(self):
        package = crate(os.path.join(SCRATCH, "lost"), "Zlib", [(".cargo-ok", "")])
        with self.assertRaises(ValueError):
            credits.texts(package, "")

    def test_shared_texts_are_written_once(self):
        files = [("LICENSE", "same\n"), (".cargo-ok", "")]
        first = crate(os.path.join(SCRATCH, "first"), "MIT", files)
        second = crate(os.path.join(SCRATCH, "second"), "MIT", files)
        text = credits.render([first, second], [])
        self.assertEqual(text.count("````\nsame\n````"), 1)
        self.assertIn("For first, second.", text)
        self.assertIn("| first | 1.0.0 | MIT | 1 |", text)
        self.assertIn("| second | 1.0.0 | MIT | 1 |", text)

    def test_the_fonts_libraries_and_palettes_are_on_file(self):
        paths = [os.path.join(credits.ROOT, path) for _, path in credits.FONTS]
        kept = credits.LIBRARIES + credits.DATA + credits.PALETTES
        paths += [os.path.join(credits.TEMPLATES, path) for _, path in kept]
        self.assertTrue(all(os.path.getsize(path) > 0 for path in paths))
