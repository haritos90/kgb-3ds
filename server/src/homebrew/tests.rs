use std::io::{self, Read};

use sha2::{Digest, Sha256};

use super::*;
use crate::card::gathered::tests::Kept;
use crate::pump::BUFFER_SIZE;
use crate::store::words::MOST_NAME_BYTES;

pub(crate) mod swapped;

pub(crate) const HEADER: &str =
    "name\tversion\treleased\tids\tfiles\tauthor\tcategories\tlicence\tstars\tdescription\tapp\tsaves";
/// Names a details file, as every row must.
pub(crate) const APP: &str = "0123456789abcdef0123456789ABCDEF";

/// Too long by one digit for a launcher's hash.
const APP_ODD: &str = "0123456789abcdef0123456789abcdef0";

/// A table as published, from its rows.
pub(crate) fn published(releases: &[Release]) -> String {
    let rows = releases.iter().map(|release| {
        let ids: Vec<String> = release.ids.iter().map(|id| format!("{id:X}")).collect();
        let stars = release.stars.map_or_default(|stars| stars.to_string());
        let packed = release.packed.map_or_default(|number| number.to_string());
        let saves = match release.saves {
            Saves::Unjudged => "",
            Saves::Card => "card",
            Saves::SettingsOnly => "settings-only",
            Saves::Nothing => "none",
            Saves::Unknown => "unknown",
        };
        let cells = [
            &release.name,
            &release.version,
            &release.released,
            &ids.join("|"),
            &release.files.join("|"),
            &release.author,
            &release.categories.join("|"),
            &release.licence,
            &stars,
            &release.description,
            &release.app,
            saves,
            &release.launcher,
            &packed,
            &release.called.join("|"),
        ];
        cells.join("\t") + "\n"
    });
    format!("{HEADER}\tlauncher\tpacked\tcalled\n{}", rows.collect::<String>())
}

/// A made-up app, `name` its file's name too.
pub(crate) fn app(name: &str, version: &str, released: &str) -> Release {
    Release {
        name: name.into(),
        version: version.into(),
        released: released.into(),
        files: vec![format!("%3DSX%/{name}.3dsx")],
        app: APP.into(),
        ..Release::default()
    }
}

/// Twelve cells, `cells` replacing the first ones.
fn row(cells: &[&str]) -> String {
    let fill = [
        "Sample",
        "v1.0.0",
        "2026-05-01",
        "1A2B3",
        "%3DSX%/Sample.3dsx",
        "Pat",
        "app",
        "mit",
        "4",
        "A test.",
        APP,
        "card",
    ];
    let mut row: Vec<&str> = fill.to_vec();
    row[..cells.len()].copy_from_slice(cells);
    row.join("\t")
}

fn parsed(rows: &[String]) -> Releases {
    Releases::parse(&format!("{HEADER}\n{}\n", rows.join("\n"))).unwrap()
}

fn names(list: &Releases) -> Vec<&str> {
    list.releases.iter().map(|release| release.name.as_str()).collect()
}

fn sample() -> Release {
    Release {
        name: "Sample".into(),
        version: "v1.0.0".into(),
        released: "2026-05-01".into(),
        ids: vec![0x1_A2B3],
        files: vec!["%3DSX%/Sample.3dsx".into()],
        author: "Pat".into(),
        categories: vec!["app".into()],
        licence: "mit".into(),
        stars: Some(4),
        description: "A test.".into(),
        app: APP.into(),
        saves: Saves::Card,
        ..Release::default()
    }
}

#[test]
fn every_cell_is_read() {
    assert_eq!(parsed(&[row(&[])]), Releases { releases: vec![sample()], skipped: 0 });
    let blank = parsed(&[row(&["Blank", "", "", "", "", "", "", "", "", "", APP, ""])]);
    assert_eq!(blank.releases, [Release { name: "Blank".into(), app: APP.into(), ..Release::default() }]);
    let many = parsed(&[row(&["Many", "v2", "", "BEEF5|88B962", "/a.3dsx|%NDS%/b.nds||", "", "app|game"])]);
    let release = &many.releases[0];
    assert_eq!((release.ids.as_slice(), release.files.len()), (&[0xB_EEF5, 0x88_B962][..], 2));
    assert_eq!(release.categories, ["app", "game"]);
    assert_eq!(release.file_names().collect::<Vec<_>>(), ["a.3dsx", "b.nds"]);
    assert_eq!(release.homebrew_names().count(), 0);
}

#[test]
fn a_written_table_reads_back() {
    let judged = [Saves::SettingsOnly, Saves::Nothing, Saves::Unknown, Saves::Unjudged];
    let mut rows = vec![sample()];
    rows.extend(judged.map(|saves| Release { saves, ..app("Paddle", "v2", "") }));
    assert_eq!(Releases::parse(&published(&rows)), Some(Releases { releases: rows, skipped: 0 }));
}

#[test]
fn letters_that_show_nothing_or_turn_the_text_stay_out_of_every_row() {
    let marked = |text: &str| format!(" \u{202e}{text}\u{200b}\u{7} ");
    let [name, version, author, licence] = ["Sample", "v1.0.0", "Pat", "mit"].map(marked);
    let (categories, description) = (format!("{}|\u{200b}", marked("app")), marked("A\u{2066} test."));
    let cells = [
        &name,
        &version,
        "2026-05-01",
        "1A2B3",
        "%3DSX%/Sample.3dsx",
        &author,
        &categories,
        &licence,
        "4",
        description.as_str(),
    ];
    assert_eq!(parsed(&[row(&cells)]), Releases { releases: vec![sample()], skipped: 0 });
    let list = parsed(&[row(&["\u{202e}\u{200b} "]), row(&["Kept"])]);
    assert_eq!((names(&list), list.skipped), (vec!["Kept"], 1), "a name of nothing seen");
}

#[test]
fn a_text_past_what_the_lists_show_is_cut() {
    let long = "Ж".repeat(MOST_NAME_BYTES);
    let told = "Ж".repeat(MOST_DESCRIPTION_BYTES);
    let release = parsed(&[row(&[&long, &long, "", "", "", &long, "app", &long, "", &told])]).releases.remove(0);
    let texts = [&release.name, &release.version, &release.author, &release.licence];
    assert_eq!(texts.map(String::len), [MOST_NAME_BYTES; 4]);
    assert_eq!(release.description.len(), MOST_DESCRIPTION_BYTES);
}

#[test]
fn rows_that_break_a_rule_are_skipped_and_counted() {
    let short = row(&[]).rsplit_once('\t').unwrap().0.to_string();
    let long = format!("{}\textra", row(&[]));
    let broken = [
        short,
        long,
        String::new(),
        row(&[""]),
        row(&["Day", "v1", "2026-13-01"]),
        row(&["Day", "v1", "2026-2-01"]),
        row(&["Day", "v1", "01-05-2026"]),
        row(&["Ids", "v1", "", "XYZ"]),
        row(&["Ids", "v1", "", "+1A"]),
        row(&["Ids", "v1", "", "00040000000BEEF50"]),
        row(&["Files", "v1", "", "", "Sample.3dsx"]),
        row(&["Stars", "v1", "", "", "", "", "", "", "12a"]),
        row(&["Stars", "v1", "", "", "", "", "", "", "99999999999"]),
        row(&["App", "v1", "", "", "", "", "", "", "", "", "0123"]),
        row(&["App", "v1", "", "", "", "", "", "", "", "", "0123456789abcdef0123456789abcdeg"]),
    ];
    let mut rows = broken.to_vec();
    rows.insert(4, row(&["Kept"]));
    let list = parsed(&rows);
    assert_eq!((names(&list), list.skipped), (vec!["Kept"], broken.len()));
}

#[test]
fn a_save_word_of_a_newer_table_reads_as_unknown() {
    let list = parsed(&[row(&["Later", "v1", "", "", "", "", "", "", "", "", APP, "maybe"])]);
    assert_eq!((list.releases[0].saves, list.skipped), (Saves::Unknown, 0));
}

#[test]
fn a_table_needs_all_its_columns() {
    assert_eq!(Releases::parse(""), None);
    assert_eq!(Releases::parse(HEADER), Some(Releases::default()));
    assert_eq!(Releases::parse(&format!("{HEADER}\n")), Some(Releases::default()));
    for column in COLUMNS {
        let renamed: Vec<&str> = HEADER.split('\t').map(|name| if name == column { "other" } else { name }).collect();
        assert_eq!(Releases::parse(&format!("{}\n{}\n", renamed.join("\t"), row(&[]))), None, "{column}");
    }
    let former = "checked\t1\nname\tversion\treleased\tids\tfiles\ttitle\tabout\thow\tplaces\tmarker\tgames\tsaves\n";
    assert_eq!(Releases::parse(former), None);
}

/// The app of a table whose row ends with `cells`.
fn later(cells: [&str; 6]) -> Release {
    let header = format!("{HEADER}\t{}", LATER_COLUMNS.join("\t"));
    Releases::parse(&format!("{header}\n{}\t{}\n", row(&[]), cells.join("\t"))).unwrap().releases.remove(0)
}

#[test]
fn later_columns_are_read_where_the_table_has_them() {
    let made = || Release { consoles: Consoles::Both, ai_made: AiMade::Minor, ..sample() };
    let launcher = "00112233445566778899aabbccddeeff";
    let called = vec!["Sample".into(), "Sample 2".into()];
    let (added, packed) = (Some(20 * DAY_SECONDS), Some(5168));
    let whole = Release { added, packed, launcher: launcher.into(), called: called.into(), ..made() };
    assert_eq!(later(["1970-01-21", "5168", launcher, "Sample||\u{200b}| Sample 2", "3DS|DS", "minor"]), whole);
    for unsound in [
        ["", "", "", "", "", ""],
        ["soon", "-1", "0011", "|", "|", "maybe"],
        ["1970-13-01", "65536", "hash", "\u{200b}", "Wii", "Yes"],
        ["1970-1-2", "0", APP_ODD, "", "3ds", " no"],
    ] {
        assert_eq!(later(unsound), sample(), "{unsound:?}");
    }
}

#[test]
fn an_app_is_new_for_a_month_after_the_day_it_joined() {
    let joined = 1000 * DAY_SECONDS;
    let month = NEWS_KEPT.as_secs();
    let is_new = |added, now| Release { added, ..sample() }.is_new(now);
    assert!(is_new(Some(joined), joined) && is_new(Some(joined), joined + month - 1));
    assert!(!is_new(Some(joined), joined + month) && !is_new(None, joined));
    // Its day has begun elsewhere, but not here.
    assert!(is_new(Some(joined), joined - DAY_SECONDS) && !is_new(Some(joined), joined - DAY_SECONDS - 1));
}

#[test]
fn a_column_unknown_here_is_ignored() {
    let text = format!("{HEADER}\tmirror\n{}\thttps://example.com/a\n{}\n", row(&["Wide"]), row(&["Narrow"]));
    let list = Releases::parse(&text).unwrap();
    assert_eq!((names(&list), list.skipped), (vec!["Wide"], 1));
    assert_eq!(list.releases[0], Release { name: "Wide".into(), ..sample() });
}

#[test]
fn columns_are_found_by_name_in_any_order() {
    let turned = |line: &str| {
        let mut cells: Vec<&str> = line.split('\t').collect();
        cells.reverse();
        cells.insert(3, "between");
        cells.join("\t")
    };
    let list = Releases::parse(&format!("{}\n{}\n", turned(HEADER), turned(&row(&[])))).unwrap();
    assert_eq!(list, Releases { releases: vec![sample()], skipped: 0 });
}

#[test]
fn twilight_menu_gains_the_title_its_row_lacks() {
    let row_of = |name: &str, id: &str| parsed(&[row(&[name, "v27", "", id])]).releases.remove(0).ids;
    let title = known::TWILIGHT_TITLE;
    assert_eq!(row_of("TWiLight Menu++", ""), [title]);
    assert_eq!(row_of("twilight menu++", "1A2B3"), [0x1_A2B3, title]);
    assert_eq!(row_of("TWiLight Menu++", "0004800453524C41"), [title]);
    assert_eq!(row_of("Sample", ""), [0_u64; 0]);
}

/// A body that arrives in pieces of these repeating sizes.
struct Dripping<'a> {
    left: &'a [u8],
    sizes: std::iter::Cycle<std::slice::Iter<'a, usize>>,
}

impl Read for Dripping<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let size = self.sizes.next().map_or(0, |size| into.len().min(*size));
        self.left.read(&mut into[..size])
    }
}

#[test]
fn a_table_that_arrives_in_pieces_is_written_in_aligned_blocks() {
    let bytes: Vec<u8> = (0..3 * BUFFER_SIZE + 9).map(|at| (at % 251) as u8).collect();
    for sizes in [vec![16_384, 211, 5], vec![BUFFER_SIZE], vec![1_369]] {
        let (mut body, mut file) = (Dripping { left: &bytes, sizes: sizes.iter().cycle() }, Kept::default());
        let digest = signed::pour(&mut body, &mut file, bytes.len() as u64).unwrap();
        assert!(file.bytes == bytes && digest == Sha256::digest(&bytes)[..], "{sizes:?}");
        assert_eq!(file.starts, [0, 1, 2, 3].map(|block| block * BUFFER_SIZE), "{sizes:?}");
    }
    let mut body = Dripping { left: &bytes, sizes: [1_369].iter().cycle() };
    assert!(signed::pour(&mut body, &mut Kept::default(), bytes.len() as u64 - 1).is_err(), "too large");
}
