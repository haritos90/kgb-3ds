"""Tests tools/catalog.py on hand-written records and titles.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import unittest

import catalog


def record(meta, flags=()):
    return {"metadata_3dsdb": meta, "quality_flags": list(flags)}


class StoreTest(unittest.TestCase):
    def test_words_in_any_language_become_keys_in_table_order(self):
        meta = {
            "genres": ["レース", "Party", "Other"],
            "features": ["amiibo", "すれちがい通信対応", "Displays 3D Visuals"],
            "languages": ["ru", "en", "xx"],
            "platform_name": "3DSカード/ダウンロードソフト",
        }
        self.assertEqual(catalog.store(record(meta)), ("party|racing", "streetpass|amiibo", "en|ru", "card_download"))

    def test_a_virtual_console_game_keeps_its_system(self):
        meta = {"genres": ["Action"], "languages": ["en"], "platform_name": "GAME BOY"}
        self.assertEqual(catalog.store(record(meta)), ("action", "", "en", "game_boy"))

    def test_another_release_and_missing_data_give_empty_cells(self):
        meta = {"genres": ["Action"], "platform_name": "NES"}
        self.assertEqual(catalog.store(record(meta, [catalog.OTHER_RELEASE])), ("", "", "", ""))
        self.assertEqual(catalog.store({"quality_flags": []}), ("", "", "", ""))
        self.assertEqual(catalog.store(record({"platform_name": "Software Update"})), ("", "", "", ""))



def entry(kind, name="", raw=None, updates=(), dlc=(), bases=(), meta=None, flags=()):
    """A catalogue title of `kind`, related to the titles named."""
    found = {
        "kind": kind,
        "name": name,
        "quality_flags": list(flags),
        "relationships": {"updates": list(updates), "dlc": list(dlc), "base_titles": list(bases)},
    }
    if raw is not None:
        found["latest_version"] = {"raw": raw}
    if meta is not None:
        found["metadata_3dsdb"] = meta
    return found


GAME = "0004000000F00100"
UPDATE = "0004000E00F00100"
DLC = "0004008C00F00100"
LONE_UPDATE = "0004000E00F00200"
LONE_DLC = "0004008C00F00200"


class VersionTest(unittest.TestCase):
    def test_a_raw_version_unpacks_into_six_six_and_four_bits(self):
        self.assertEqual(catalog.version(0), "0.0.0")
        self.assertEqual(catalog.version(5 << 10 | 2 << 4 | 1), "5.2.1")
        self.assertEqual(catalog.version(0xFFFE), "63.63.14")

    def test_a_version_out_of_range_stops_the_table(self):
        for raw in (-1, 0xFFFF):
            with self.assertRaises(ValueError):
                catalog.version(raw)

    def test_the_newest_listed_version_wins_and_unknown_titles_are_skipped(self):
        titles = {UPDATE: entry("update", raw=16), LONE_UPDATE: entry("update", raw=1040)}
        self.assertEqual(catalog.newest(titles, [UPDATE, LONE_UPDATE, DLC]), "1.1.0")
        self.assertEqual(catalog.newest(titles, [DLC]), "")
        self.assertEqual(catalog.newest(titles, []), "")


class ReleasedTest(unittest.TestCase):
    def test_a_release_date_counts_days_from_1970(self):
        self.assertEqual(catalog.released(record({"release_date_on_eshop": "1970-01-02"})), "1")
        self.assertEqual(catalog.released(record({"release_date_on_eshop": "2011-02-26"})), "15031")

    def test_no_date_or_another_releases_date_gives_an_empty_cell(self):
        dated = {"release_date_on_eshop": "2011-02-26"}
        self.assertEqual(catalog.released(record(dated, [catalog.OTHER_RELEASE])), "")
        self.assertEqual(catalog.released(record({})), "")
        self.assertEqual(catalog.released({"quality_flags": []}), "")


class RowsTest(unittest.TestCase):
    def titles(self):
        meta = {"genres": ["Puzzle"], "languages": ["en"], "release_date_on_eshop": "1970-01-11"}
        return {
            GAME: entry("game", " Sample  Quest ", updates=[UPDATE], dlc=[DLC], meta=meta),
            UPDATE: entry("update", "Sample Quest", raw=2 << 10, bases=[GAME]),
            DLC: entry("dlc", "Sample Quest", raw=3 << 4, bases=[GAME]),
            LONE_DLC: entry("dlc", "Lone Pack", raw=1),
            LONE_UPDATE: entry("update", "Lone Patch", raw=17),
        }

    def test_a_base_title_carries_its_newest_update_dlc_and_store_data(self):
        found = list(catalog.base_rows(self.titles()))
        self.assertEqual(found, [(GAME, "game", "2.0.0", "0.3.0", "10", "puzzle", "", "en", "", "Sample Quest")])

    def test_add_ons_without_a_base_join_by_low_half_under_the_update(self):
        found = list(catalog.addon_rows(self.titles()))
        expected = (LONE_UPDATE, catalog.ADDON_KIND, "0.1.1", "0.0.1", "", "", "", "", "", "Lone Patch")
        self.assertEqual(found, [expected])

    def test_rows_are_sorted_and_refuse_two_titles_with_one_low_half(self):
        found = catalog.rows({"titles": self.titles()})
        self.assertEqual([row[0] for row in found], [GAME, LONE_UPDATE])
        clash = {**self.titles(), "0004800400F00100": entry("dsiware", "Other")}
        with self.assertRaises(ValueError):
            catalog.rows({"titles": clash})


if __name__ == "__main__":
    unittest.main()
