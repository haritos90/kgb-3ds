"""Tests tools/homebrew.py against a hand-written unistore; no network.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import hashlib
import json
import os
import shutil
import subprocess
import unittest
import unittest.mock

import homebrew
import homebrew_table

HERE = os.path.dirname(os.path.abspath(__file__))
SAMPLE = os.path.join(HERE, "fixtures", "sample.unistore")
TABLE = os.path.join(HERE, "fixtures", "sample.tsv")
NOW = 1795700000
SCRATCH = os.path.join(HERE, "..", "target", "homebrew-tool-unit")


def fixture(name):
    with open(os.path.join(HERE, "fixtures", name), encoding="utf-8", newline="") as file:
        return file.read()


def sample():
    with open(SAMPLE, encoding="utf-8") as file:
        return json.load(file)


def entry(**info):
    return {"storeContent": [{"info": info}]}


def rows(store):
    return homebrew.table(store, NOW).split("\n")[2:-1]


class Conversion(unittest.TestCase):
    def test_the_sample_gives_the_table_the_console_reads(self):
        with open(TABLE, encoding="utf-8", newline="") as file:
            self.assertEqual(homebrew.table(sample(), NOW), file.read())

    def test_only_3ds_entries_are_kept(self):
        self.assertEqual(rows(entry(title="a", console=["NDS"])), [])
        self.assertEqual(rows(entry(title="a", console=["3ds"])), ["a\t\t\t\t\t\t\t\t\t\t\t"])
        self.assertEqual(rows(entry(title="a")), [])
        self.assertEqual(rows({"storeContent": ["text", {"info": "text"}, {"other": {}}]}), [])

    def test_fields_follow_the_console_rules(self):
        info = {
            "console": ["3DS"],
            "title": "Two\tWords|Here\n",
            "version": "v1\u0085",
            "last_updated": "2026-02-30 at 10:00 (UTC)",
            "title_ids": [1, True, -1, 2.0, 4294967296, 255, "7"],
            "installed_files": ["%3DSX%/a.3DSX", "%3DSX%/.3dsx", "%3DSX%/b/", "/c.3dsx", "%3DSX%/d|e.3dsx"],
        }
        self.assertEqual(rows({"storeContent": [{"info": info}]}), ["Two Words Here\tv1\t2026-02-30\t1|FF\ta.3DSX|d e.3dsx\t\t\t\t\t\t\t"])

    def test_release_dates_need_their_shape(self):
        days = ["2026-10-13 at", "2026-13-01", "2026-00-10", "2026/10/13", "soon", ""]
        found = [homebrew.released({"last_updated": day}) for day in days]
        self.assertEqual(found, ["2026-10-13", "", "", "", "", ""])

    def test_a_list_without_apps_is_refused(self):
        with self.assertRaises(TypeError):
            homebrew.table({"storeInfo": {}}, NOW)


TWILIGHT = {
    "info": {"title": "TWiLight Menu++", "version": "v27.25.1", "console": ["NDS"], "title_ids": [255]},
    "TWiLight Menu++": [
        {"file": "TWiLightMenu-3DS.7z", "type": "downloadRelease"},
        {"file": "/TWiLightMenu-3DS.7z", "input": "^TWiLight Menu.cia", "type": "extractFile"},
    ],
}
UPDATER = ("Universal-Team/Universal-Updater", "Universal-Updater", "43917", "Universal-Updater.3dsx")
RELEASE = {"tag_name": "v4.0.0", "published_at": "2026-05-01T10:00:00Z"}
GODMODE = ("d0k3/GodMode9", "GodMode9", "", "GodMode9.firm")
FIRMS = [
    ("LumaTeam/Luma3DS", "Luma3DS", "", "boot.firm"),
    GODMODE,
    ("profi200/open_agb_firm", "open_agb_firm", "", "open_agb_firm.firm"),
]


def raising(repo):
    raise OSError("offline")


class Sources(unittest.TestCase):
    def test_a_ds_entry_with_a_3ds_download_is_kept(self):
        self.assertEqual(rows({"storeContent": [TWILIGHT]}), ["TWiLight Menu++\tv27.25.1\t\tFF\t\t\t\t\t\t\t\t"])

    def test_listed_ids_get_an_override(self):
        ids = {"twilight menu++": [0x0004800453524C41]}
        found = homebrew.table({"storeContent": [TWILIGHT]}, NOW, overrides=ids).split("\n")[2:-1]
        self.assertEqual(found, ["TWiLight Menu++\tv27.25.1\t\tFF\t\t\t\t\t\t\t\t"])
        bare = {"info": {"title": "TWiLight Menu++", "console": ["3DS"]}}
        found = homebrew.table({"storeContent": [bare]}, NOW, overrides=ids).split("\n")[2:-1]
        self.assertEqual(found, ["TWiLight Menu++\t\t\t4800453524C41\t\t\t\t\t\t\t\t"])

    def test_the_override_table_is_read(self):
        with open(homebrew.IDS_TABLE, encoding="utf-8") as file:
            self.assertEqual(homebrew.parse_ids(file.read()), {"twilight menu++": [0x0004800453524C41]})
        for bad in ["name\n", homebrew.IDS_HEADER + "\na\n", homebrew.IDS_HEADER + "\na\t10000000000000000\n"]:
            with self.assertRaises(ValueError):
                homebrew.parse_ids(bad)

    def test_a_download_name_is_enough(self):
        store = {"storeContent": [{"info": {"title": "a", "console": ["NDS"]}, "x.CIA": {}}]}
        self.assertEqual(rows(store), ["a\t\t\t\t\t\t\t\t\t\t\t"])

    def test_ds_only_entries_stay_out(self):
        store = {"storeContent": [{"info": {"title": "a", "console": ["NDS"]}, "a.nds": {"script": [{"file": "a.dsi"}]}}]}
        self.assertEqual(rows(store), [])

    def test_a_release_gives_a_row(self):
        found = homebrew.github_rows([UPDATER], set(), [], lambda repo: RELEASE)
        self.assertEqual(found, ["Universal-Updater\tv4.0.0\t2026-05-01\t43917\tUniversal-Updater.3dsx\t\t\t\t\t\t\t"])

    def test_an_app_universal_db_has_gets_no_second_row(self):
        have = {"universal-updater\tv3\t\t\t"}
        self.assertEqual(homebrew.github_rows([UPDATER], have, [], lambda repo: RELEASE), [])
        have = {"Other\tv3\t\t43917\t"}
        self.assertEqual(homebrew.github_rows([UPDATER], have, [], lambda repo: RELEASE), [])
        have = {"Other\tv3\t\t\tUniversal-Updater.3dsx"}
        self.assertEqual(homebrew.github_rows([UPDATER], have, [], lambda repo: RELEASE), [])

    def test_a_failure_keeps_the_previous_row(self):
        old = ["Universal-Updater\tv3.0.0\t2025-01-01\t43917\tUniversal-Updater.3dsx\t\t\t\t\t\t\t"]
        self.assertEqual(homebrew.github_rows([UPDATER], set(), old, raising), old)
        self.assertEqual(homebrew.github_rows([UPDATER], set(), old, lambda repo: {"message": "limit"}), old)
        self.assertEqual(homebrew.github_rows([UPDATER], set(), [], raising), [])

    def test_the_hand_kept_table_is_read(self):
        with open(homebrew.GITHUB_TABLE, encoding="utf-8") as file:
            apps = homebrew.parse_github(file.read())
        self.assertIn(UPDATER, apps)
        self.assertTrue(all(app in apps for app in FIRMS))
        with self.assertRaises(ValueError):
            homebrew.parse_github("repo\tname\n")
        with self.assertRaises(ValueError):
            homebrew.parse_github(homebrew.GITHUB_HEADER + "\na\tb\n")

    def test_update_adds_the_github_rows(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        homebrew.update(SCRATCH, {"storeContent": [TWILIGHT]}, NOW, [UPDATER], lambda repo: RELEASE)
        table = homebrew_table.read(os.path.join(SCRATCH, homebrew_table.TABLE))
        self.assertIn("Universal-Updater\tv4.0.0\t2026-05-01\t43917\tUniversal-Updater.3dsx\t\t\t\t\t\t\t\n", table)
        homebrew.update(SCRATCH, {"storeContent": [TWILIGHT]}, NOW + 1, [UPDATER], raising)
        self.assertEqual(homebrew_table.read(os.path.join(SCRATCH, homebrew_table.TABLE)), table)


    def test_a_listed_app_gains_the_hand_kept_names(self):
        info = {"title": "GodMode9", "version": "v2.2.3", "last_updated": "2026-03-31 at 13:36 (UTC)", "console": ["3DS"]}
        more = homebrew.additions([GODMODE])
        found = homebrew.table({"storeContent": [{"info": info}]}, NOW, more=more).split("\n")[2:-1]
        self.assertEqual(found, ["GodMode9\tv2.2.3\t2026-03-31\t\tGodMode9.firm\t\t\t\t\t\t\t"])

    def test_added_names_and_ids_come_once(self):
        info = {"title": "A", "console": ["3DS"], "title_ids": [10], "installed_files": ["%3DSX%/a.3dsx"]}
        more = homebrew.additions([("o/a", "a", "a|B", "a.3dsx|a.firm")])
        self.assertEqual(homebrew.row(info, more=more), "A\t\t\tA|B\ta.3dsx|a.firm\t\t\t\t\t\t\t")

    def test_update_asks_github_only_for_apps_universal_db_lacks(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        asked = []
        info = {"title": "GodMode9", "version": "v2.2.3", "console": ["3DS"]}

        def fetch(repo):
            asked.append(repo)
            return RELEASE

        homebrew.update(SCRATCH, {"storeContent": [{"info": info}]}, NOW, [UPDATER, GODMODE], fetch)
        table = homebrew_table.read(os.path.join(SCRATCH, homebrew_table.TABLE))
        self.assertIn("GodMode9\tv2.2.3\t\t\tGodMode9.firm\t\t\t\t\t\t\t\n", table)
        self.assertEqual(asked, ["Universal-Team/Universal-Updater"])


class About(unittest.TestCase):
    def test_a_short_line_stays(self):
        self.assertEqual(homebrew.shorten("Fast and\nsimple\ttool"), "Fast and simple tool")
        self.assertEqual(homebrew.shorten("x" * 90), "x" * 90)

    def test_a_long_line_is_cut_at_a_word(self):
        found = homebrew.shorten("word " * 30)
        self.assertEqual(found, "word " * 16 + "word" + homebrew.CUT)
        self.assertLessEqual(len(found), homebrew.ABOUT_LIMIT)
        self.assertLessEqual(len(homebrew.shorten("a" * 200)), homebrew.ABOUT_LIMIT)

    def test_emoji_shortcodes_go(self):
        self.assertEqual(homebrew.shorten("GodMode9 Explorer :godmode: a browser"), "GodMode9 Explorer a browser")

    def test_universal_db_gives_its_description(self):
        info = {"title": "A", "console": ["3DS"], "description": "Does\nthings"}
        self.assertEqual(homebrew.row(info), "A\t\t\t\t\t\tDoes things\t\t\t\t\t")

    def test_the_repository_wins_and_a_title_shows_when_it_differs(self):
        info = {"title": "A", "console": ["3DS"], "description": "Store text"}
        app = ("o/a", "A", "", "")
        repos = {"o/a": homebrew.repo_about({"name": "a-repo", "description": "Repository text"})}
        found = homebrew.row(info, more=homebrew.additions([app], repos))
        self.assertEqual(found, "A\t\t\t\t\ta-repo\tRepository text\t\t\t\t\t")
        same = {"o/a": ("A", "")}
        self.assertEqual(homebrew.row(info, more=homebrew.additions([app], same)), "A\t\t\t\t\t\tStore text\t\t\t\t\t")

    def test_a_release_row_takes_the_repository_about(self):
        about = ("Updater", "Installs homebrew")
        found = homebrew.github_rows([UPDATER], set(), [], lambda repo: RELEASE, {UPDATER[0]: about})
        self.assertEqual(found, ["Universal-Updater\tv4.0.0\t2026-05-01\t43917\tUniversal-Updater.3dsx\tUpdater\tInstalls homebrew\t\t\t\t\t"])

    def test_the_previous_description_stays_when_the_repository_is_silent(self):
        old = ["Universal-Updater\tv3.0.0\t2025-01-01\t43917\tUniversal-Updater.3dsx\t\tOld words\t\t\t\t\t"]
        found = homebrew.github_rows([UPDATER], set(), old, lambda repo: RELEASE)
        self.assertEqual(found, [old[0].replace("v3.0.0", "v4.0.0").replace("2025-01-01", "2026-05-01")])

    def test_update_reads_the_repositories_of_the_hand_kept_apps(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        info = {"title": "GodMode9", "version": "v2.2.3", "console": ["3DS"], "description": "Store"}
        repo = {"name": "GodMode9", "description": "GodMode9 Explorer :godmode:"}

        def describe(name):
            return repo if name == GODMODE[0] else raising(name)

        homebrew.update(SCRATCH, {"storeContent": [{"info": info}]}, NOW, [GODMODE], raising, None, describe)
        table = homebrew_table.read(os.path.join(SCRATCH, homebrew_table.TABLE))
        self.assertIn("GodMode9\tv2.2.3\t\t\tGodMode9.firm\t\tGodMode9 Explorer\t\t\t\t\t\n", table)

    def test_a_table_in_another_layout_has_no_patch(self):
        self.assertIsNone(homebrew_table.patch("checked\t1\nname\tversion\na\tv1\n", make(A)))


class SourcesTable(unittest.TestCase):
    def test_the_hand_kept_table_is_read(self):
        with open(homebrew.SOURCES_TABLE, encoding="utf-8") as file:
            found = homebrew.parse_sources(file.read())
        self.assertEqual(found["luma3ds"], ("luma", "/boot.firm", "", "", ""))
        self.assertEqual(found["godmode9"], ("firm", "/luma/payloads/*.firm", "GodMode9 v", "", ""))
        agb = found["open_agb_firm"]
        self.assertEqual((agb[2], agb[3]), ("", "gba:/gba:/3ds/open_agb_firm/lastdir.txt"))
        self.assertEqual(agb[4], "/3ds/open_agb_firm/saves:/3ds/open_agb_firm/config.ini:[general]useSavesFolder:true")
        twilight = ("file", "/_nds/TWiLightMenu/settings.srldr", "v")
        games = "ds:/roms/nds:/_nds/TWiLightMenu/settings.ini:ROM_FOLDER|dsi:/roms/dsi"
        self.assertEqual(found["twilight menu++"], twilight + (games, "saves"))

    def test_a_bad_table_is_refused(self):
        head = homebrew.SOURCES_HEADER
        rows = ["a\tluma", "a\tother\t/x\t\t\t", "a\tfile\t/x\tv\tpsp:/psp\t", "a\tfile\t/x\tv\tds:roms\t"]
        rows += ["a\tfile\t/x\tv\tgba\t", "a\tfile\t/x\tv\t\t/s:/c.ini:key", "a\tfile\t/x\tv\t\ts:c.ini:key:on"]
        for bad in ["name\n"] + [f"{head}\n{row}\n" for row in rows]:
            with self.assertRaises(ValueError):
                homebrew.parse_sources(bad)

    def test_rows_take_their_source_by_name(self):
        sources = homebrew.parse_sources(f"{homebrew.SOURCES_HEADER}\nA\tfile\t/a.bin|/b.bin\tv\tgba:/g\ts\n")
        text = homebrew.table(entry(title="a", console=["3ds"]), NOW, sources=sources)
        self.assertEqual(text.split("\n")[2], "a\t\t\t\t\t\t\tfile\t/a.bin|/b.bin\tv\tgba:/g\ts")
        self.assertEqual(rows(entry(title="b", console=["3ds"])), ["b" + "\t" * 11])

    def test_a_source_reaches_a_release_row_and_the_kept_row(self):
        sources = homebrew.parse_sources(f"{homebrew.SOURCES_HEADER}\nUniversal-Updater\tfile\t/u.bin\tv\t\t\n")
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        homebrew.update(SCRATCH, {"storeContent": [TWILIGHT]}, NOW, [UPDATER], lambda repo: RELEASE, None, None, sources)
        table = homebrew_table.read(os.path.join(SCRATCH, homebrew_table.TABLE))
        self.assertIn("Universal-Updater.3dsx\t\t\tfile\t/u.bin\tv\t\t\n", table)


class Update(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)

    def tearDown(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)

    def files(self):
        with open(os.path.join(SCRATCH, homebrew.HASH), encoding="utf-8") as digest:
            return homebrew_table.read(os.path.join(SCRATCH, homebrew_table.TABLE)), digest.read()

    def test_the_table_is_gzip_without_name_or_time(self):
        homebrew.update(SCRATCH, sample(), NOW)
        with open(os.path.join(SCRATCH, homebrew_table.TABLE), "rb") as file:
            data = file.read()
        self.assertEqual(data[:4], bytes([0x1F, 0x8B, 8, 0]))
        self.assertEqual(data[4:8], bytes(4))
        self.assertEqual(data, homebrew_table.pack(homebrew_table.unpack(data)))
        self.assertLess(len(data), 20000)

    def test_the_hash_is_the_tables_and_the_runs_time_follows(self):
        self.assertTrue(homebrew.update(SCRATCH, sample(), NOW))
        table, digest = self.files()
        self.assertEqual(digest, hashlib.sha256(table.encode("utf-8")).hexdigest() + f"\nsigned\t{NOW}\n")
        self.assertFalse(os.path.exists(os.path.join(SCRATCH, homebrew_table.TABLE + ".part")))

    def test_the_same_apps_keep_the_table_and_its_hash(self):
        homebrew.update(SCRATCH, sample(), NOW)
        before = self.files()
        self.assertFalse(homebrew.update(SCRATCH, sample(), NOW + 86400))
        self.assertEqual(self.files(), before)

    def test_new_apps_write_both_files(self):
        homebrew.update(SCRATCH, sample(), NOW)
        before = self.files()
        store = sample()
        store["storeContent"][0]["info"]["version"] = "v5.4.0"
        self.assertTrue(homebrew.update(SCRATCH, store, NOW + 86400))
        table, digest = self.files()
        self.assertNotEqual(digest, before[1])
        self.assertTrue(table.startswith(f"checked\t{NOW + 86400}\n"))
        self.assertIn("Checkpoint\tv5.4.0\t", table)

    def test_a_lost_hash_is_written_again(self):
        homebrew.update(SCRATCH, sample(), NOW)
        os.remove(os.path.join(SCRATCH, homebrew.HASH))
        self.assertFalse(homebrew.update(SCRATCH, sample(), NOW + 1))
        table, digest = self.files()
        self.assertEqual(digest, hashlib.sha256(table.encode("utf-8")).hexdigest() + f"\nsigned\t{NOW + 1}\n")

    def test_a_half_size_store_is_refused_and_the_table_stays(self):
        homebrew.update(SCRATCH, sample(), NOW)
        before = self.files()
        half = sample()
        half["storeContent"] = half["storeContent"][: len(half["storeContent"]) // 2]
        with self.assertRaisesRegex(ValueError, "shrank from 6 to"):
            homebrew.update(SCRATCH, half, NOW + 1)
        self.assertEqual(self.files(), before)

    def test_the_flag_lets_a_deliberate_cut_through(self):
        homebrew.update(SCRATCH, sample(), NOW)
        half = sample()
        half["storeContent"] = half["storeContent"][: len(half["storeContent"]) // 2]
        self.assertTrue(homebrew.update(SCRATCH, half, NOW + 1, allow_shrink=True))

    def test_a_table_without_a_hand_kept_app_is_refused(self):
        with self.assertRaisesRegex(ValueError, "lacks Universal-Updater"):
            homebrew.update(SCRATCH, sample(), NOW, [UPDATER], raising)
        sources = {"twilight menu++": ("file", "", "", "", "")}
        with self.assertRaisesRegex(ValueError, "lacks twilight menu"):
            homebrew.update(SCRATCH, sample(), NOW, sources=sources)
        self.assertFalse(os.path.exists(os.path.join(SCRATCH, homebrew_table.TABLE)))
        self.assertTrue(homebrew.update(SCRATCH, sample(), NOW, [UPDATER], raising, allow_shrink=True))


def make(*rows, checked=NOW, header=homebrew_table.HEADER):
    return "\n".join([f"checked\t{checked}", header] + sorted(rows)) + "\n"


A = "a\tv1\t2026-01-01\t1\ta.3dsx\t\t\t\t\t\t\t"
B = "b\tv1\t2026-01-02\t2\tb.3dsx\t\t\t\t\t\t\t"
C = "c\tv1\t2026-01-03\t3\tc.3dsx\t\t\t\t\t\t\t"


class Patches(unittest.TestCase):
    def test_nothing_changed_gives_no_patch(self):
        self.assertIsNone(homebrew_table.patch(make(A, B), make(A, B)))

    def test_an_added_row(self):
        text = homebrew_table.patch(make(A), make(A, B, checked=NOW + 9))
        old, new = make(A), make(A, B, checked=NOW + 9)
        digest = homebrew_table.digest_of
        self.assertEqual(text, f"from {digest(old)}\nto {digest(new)}\nchecked\t{NOW + 9}\n+{B}\n")
        self.assertEqual(homebrew_table.apply(old, text), new)

    def test_a_removed_row(self):
        text = homebrew_table.patch(make(A, B), make(A))
        self.assertEqual(text.split("\n")[3:], [f"-{B}", ""])
        self.assertEqual(homebrew_table.apply(make(A, B), text), make(A))

    def test_a_changed_row_is_a_removal_and_an_addition(self):
        newer = B.replace("v1", "v2")
        text = homebrew_table.patch(make(A, B), make(A, newer))
        self.assertEqual(text.split("\n")[3:], [f"-{B}", f"+{newer}", ""])

    def test_a_header_change_gives_no_patch(self):
        self.assertIsNone(homebrew_table.patch(make(A), make(A, header=homebrew_table.HEADER + "\textra")))
        self.assertIsNone(homebrew_table.patch(make(A, header="name"), make(A)))
        self.assertIsNone(homebrew_table.patch("not a table", make(A)))

    def test_a_patch_that_does_not_fit_is_refused(self):
        text = homebrew_table.patch(make(A), make(A, B))
        self.assertIsNone(homebrew_table.apply(make(C), text))
        self.assertIsNone(homebrew_table.apply(make(A, B), text))
        self.assertIsNone(homebrew_table.apply(make(A), text.replace("\n+", "\n*")))
        self.assertIsNone(homebrew_table.apply(make(A), text.replace(homebrew_table.digest_of(make(A, B)), "0" * 64)))

    def test_the_window_holds_the_newest_versions(self):
        olds = [make(A, f"r{n}\tv\t\t\t\t\t\t\t\t", checked=n) for n in range(65, 0, -1)]
        new = make(B)
        found = homebrew_table.patches(new, olds)
        self.assertEqual(len(found), homebrew_table.WINDOW)
        self.assertEqual(set(found), {homebrew_table.digest_of(old) for old in olds[: homebrew_table.WINDOW]})
        for old in olds[: homebrew_table.WINDOW]:
            self.assertEqual(homebrew_table.apply(old, found[homebrew_table.digest_of(old)]), new)

    def test_repeats_and_the_new_version_get_no_patch(self):
        new = make(B)
        found = homebrew_table.patches(new, [make(A), new, make(A), make(C)])
        self.assertEqual(set(found), {homebrew_table.digest_of(make(A)), homebrew_table.digest_of(make(C))})

    def test_the_fixture_patch_is_what_the_tool_writes(self):
        older, newer = fixture("older.tsv"), fixture("sample.tsv")
        self.assertEqual(homebrew_table.patch(older, newer), fixture("older-to-sample.txt"))
        self.assertEqual(homebrew_table.apply(older, fixture("older-to-sample.txt")), newer)


class History(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.git("init", "-q")

    def tearDown(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)

    def git(self, *args):
        config = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
        command = ["git", "-C", SCRATCH, *config, *args]
        subprocess.run(command, check=True, capture_output=True, env=homebrew_table.detached_env())

    def commit(self, text):
        homebrew_table.write(os.path.join(SCRATCH, homebrew_table.TABLE), text)
        self.git("add", ".")
        self.git("commit", "-q", "-m", "table")

    def test_git_stays_in_its_folder_whatever_the_caller_exports(self):
        decoy = os.path.join(SCRATCH, "decoy.git")
        elsewhere = {"GIT_DIR": decoy, "GIT_WORK_TREE": os.path.dirname(SCRATCH), "GIT_INDEX_FILE": decoy + ".index"}
        with unittest.mock.patch.dict(os.environ, elsewhere):
            self.commit("a\n")
            self.assertEqual(homebrew_table.git(SCRATCH, "log", "--format=%s"), b"table\n")
        self.assertFalse(os.path.exists(decoy))

    def test_patches_follow_the_history_and_old_ones_go(self):
        old, mid = make(A), make(A, B)
        self.commit(old)
        self.commit(mid)
        homebrew_table.write(os.path.join(SCRATCH, homebrew_table.TABLE), make(A, B, C))
        self.assertEqual(homebrew_table.publish_patches(SCRATCH), 2)
        folder = os.path.join(SCRATCH, homebrew_table.PATCHES)
        stale = os.path.join(folder, "stale" + homebrew_table.PATCH_SUFFIX)
        homebrew_table.write(stale, "x")
        self.assertEqual(homebrew_table.publish_patches(SCRATCH), 2)

        def name(table):
            return homebrew_table.digest_of(table) + homebrew_table.PATCH_SUFFIX

        self.assertEqual(sorted(os.listdir(folder)), sorted(name(t) for t in (old, mid)))
        self.assertEqual(homebrew_table.apply(old, homebrew_table.read(os.path.join(folder, name(old)))), make(A, B, C))

    def test_without_history_there_are_no_patches(self):
        homebrew_table.write(os.path.join(SCRATCH, homebrew_table.TABLE), make(A))
        self.assertEqual(homebrew_table.publish_patches(SCRATCH), 0)


if __name__ == "__main__":
    unittest.main()
