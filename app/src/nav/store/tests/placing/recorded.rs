//! A version that KGB's record alone tells, on every screen.

use server::firm::Luma;
use server::homebrew::Release;
use server::homebrew::standing::Standing as Age;
use server::platform::{Media, Title};
use server::storage::STORE_FILE;
use server::store::homebrew::App as StoreApp;
use server::time::DateFormat;
use server::titles::found::{Installed as Found, Proof, Source as Told};
use server::titles::ready::Readiness;
use server::version::Version;
use ui::Label;
use ui::model::{Attribute, CellValue, Found as Place, TitleDetail, TitleLine, TitleRow};

use super::*;
use crate::nav::fact_page::group;
use crate::nav::files::edit::tests::tap_char;
use crate::nav::store::card::{More, detail, groups};
use crate::nav::tests::shoulders::together;

const MARK: &str = "KGB's record";

/// Anvil's title at `version`, where KGB put 2.4.0.
fn anvil_at(test: &str, version: &str) -> Bench {
    anvil_noted(test, ("v2.4.0", "2098-01-01"), version)
}

/// Anvil's title at `version`, where KGB put the release `noted`.
fn anvil_noted(test: &str, noted: (&str, &str), version: &str) -> Bench {
    let sd = crate::tests::card(test);
    write_note(sd.as_ref(), &earlier_note(noted, 5));
    anvil_over(sd, version)
}

/// What an earlier version notes of Anvil's title.
fn earlier_note((noted, released): (&str, &str), when: u64) -> String {
    format!("run\t\tAnvil Backup\tAnvil.cia\t{noted}\t{released}\t{when}\n=\t{ANVIL:016X}\n")
}

/// Anvil's title at `version`, beside the note on `sd`.
fn anvil_over(sd: Arc<dyn Fs>, version: &str) -> Bench {
    let mut bench = placed_over(sd, &[anvil()], &[("anvil.cia", b"none")], &unchecked());
    let title = Installed { version: if version.is_empty() { 0 } else { numbered(version) }, ..app(ANVIL, "1.0") };
    relist(&bench, &[title]);
    settle(&mut bench);
    bench
}

/// The title rows on screen, sections left out.
fn title_rows(bench: &mut Bench) -> Vec<TitleRow> {
    let Top::Titles(titles) = bench.screens().0.body else { panic!("not the titles") };
    let titles = titles.rows.rows.into_iter().filter_map(|line| match line {
        TitleLine::Title(row) => Some(row),
        TitleLine::Section { .. } => None,
    });
    titles.collect()
}

/// The only title's row and card, then its Details.
fn in_titles(bench: &mut Bench) -> (TitleRow, TitleDetail, Vec<(String, String)>) {
    bench.tap(Touch::Tab(Tab::Titles));
    let row = title_rows(bench).pop().unwrap();
    let Bottom::TitlePanel(panel) = bench.screens().1.body else { panic!("not a title's card") };
    bench.press(Key::X);
    let facts = every_fact(bench);
    bench.press(Key::B);
    bench.tap(Touch::Tab(Tab::Homebrew));
    (row, panel.item.unwrap(), facts)
}

/// What the app's card and Details tell of its version.
fn in_store(bench: &mut Bench) -> (String, bool, [Option<String>; 2]) {
    let StoreItem::App(shown) = card(bench) else { panic!("not an app") };
    let facts = details(bench);
    bench.press(Key::B);
    (shown.installed, shown.is_recorded, ["Installed", "Status"].map(|label| value(&facts, label).map(Into::into)))
}

fn cell(card: &TitleDetail, attribute: Attribute) -> &CellValue {
    &card.cells.iter().find(|cell| cell.attribute == attribute).unwrap().value
}

fn text(text: &str, tone: Tone) -> CellValue {
    CellValue::Text(text.into(), tone)
}

#[test]
fn a_version_that_a_title_tells_is_shown_as_read() {
    let mut bench = anvil_at("store-told", "2.4.1");
    let facts = ["2.4.1", "Installed"].map(|text| Some(text.into()));
    assert_eq!(in_store(&mut bench), ("2.4.1".into(), false, facts));
    let (row, card, facts) = in_titles(&mut bench);
    assert_eq!((row.detail.as_str(), row.is_recorded, row.tone), ("2.4.1", false, Tone::Plain));
    assert_eq!(cell(&card, Attribute::Version), &text("2.4.1", Tone::Plain));
    assert_eq!((card.tags, value(&facts, MARK)), (Vec::new(), None));
}

#[test]
fn a_version_that_only_the_note_knows_is_shown_as_kgbs_record() {
    let mut bench = anvil_at("store-recorded", "");
    let facts = ["2.4.0", "Update available"].map(|text| Some(format!("{text} · {MARK}")));
    assert_eq!(in_store(&mut bench), ("2.4.0".into(), true, facts));
    let (row, card, facts) = in_titles(&mut bench);
    assert_eq!((row.detail.as_str(), row.is_recorded, row.tone), ("2.4.0", true, Tone::Warn));
    assert_eq!(cell(&card, Attribute::Version), &text("2.4.0", Tone::Plain));
    assert_eq!(cell(&card, Attribute::Latest), &text("2.4.1", Tone::Good));
    assert_eq!(card.tags, [MARK]);
    assert_eq!((value(&facts, "Version"), value(&facts, MARK)), (Some("—"), Some("2.4.0")));
}

#[test]
fn the_worker_that_reads_the_card_completes_an_earlier_note() {
    let sd = crate::tests::card("store-completed");
    let (first, second) = ("0".repeat(32), "1".repeat(32));
    let content = format!("/Nintendo 3DS/{first}/{second}/title/00040000/{:08x}/content", ANVIL & 0xFFFF_FFFF);
    let tmd = format!("{content}/00000000.tmd");
    sd.mkdirs(&content).unwrap();
    sd.write_all(&tmd, b"").unwrap();
    let on = sd.stat(&tmd).unwrap().mtime.unwrap();
    write_note(sd.as_ref(), &earlier_note(("v2.4.0", "2098-01-01"), on));
    let mut bench = anvil_over(sd.clone(), "");
    bench.fake.host.add_title(Title { id: ANVIL, media: Some(Media::Sd), ..Title::default() });
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    let whole = format!("=\t{ANVIL:016X}\t0/{on}/late\n");
    let note = || String::from_utf8(sd.read_all(STORE_FILE).unwrap()).unwrap();
    assert!(note().ends_with(&whole), "{}", note());
    let facts = ["2.4.0", "Update available"].map(|text| Some(format!("{text} · {MARK}")));
    assert_eq!(in_store(&mut bench), ("2.4.0".into(), true, facts));
}

#[test]
fn titles_count_no_update_where_the_record_tells_the_newest() {
    let newest = ("v2.4.1", "2099-01-01");
    let mut bench = anvil_noted("store-recorded-number", newest, "1.0.0");
    let facts = ["2.4.1", "Installed"].map(|text| Some(format!("{text} · {MARK}")));
    assert_eq!(in_store(&mut bench), ("2.4.1".into(), true, facts));
    let (row, card, _) = in_titles(&mut bench);
    assert_eq!((row.detail.as_str(), row.is_recorded, row.tone), ("1.0.0", false, Tone::Plain));
    assert_eq!(cell(&card, Attribute::Version), &text("1.0.0", Tone::Plain));
    assert_eq!(cell(&card, Attribute::Latest), &text("—", Tone::Muted));
    assert_eq!(card.tags, [format!("Status · {MARK}")]);
    assert_eq!(bench.nav.titles.outdated_homebrew(), Some(0));
}

#[test]
fn a_typed_search_keeps_what_the_record_tells_of_a_row() {
    let newest = ("v2.4.1", "2099-01-01");
    let marked = ("store-typed-recorded", ("v2.4.0", "2098-01-01"), "", ("2.4.0", true, Tone::Warn));
    let judged = ("store-typed-number", newest, "1.0.0", ("1.0.0", false, Tone::Plain));
    for (test, noted, version, told) in [marked, judged] {
        let mut bench = anvil_noted(test, noted, version);
        let anvil = Installed { version: if version.is_empty() { 0 } else { numbered(version) }, ..app(ANVIL, "1.0") };
        relist(&bench, &[app(ANVIL - 0x100, "1.0"), anvil]);
        settle(&mut bench);
        bench.tap(Touch::Tab(Tab::Titles));
        assert_eq!(title_rows(&mut bench).len(), 2);
        together(&mut bench);
        for key in ['1', '0'] {
            tap_char(&mut bench, key);
            let [row] = &title_rows(&mut bench)[..] else { panic!("{test}: {key}") };
            assert_eq!((row.detail.as_str(), row.is_recorded, row.tone), told, "{test}: {key}");
        }
    }
}

#[test]
fn a_newer_luma_that_kgb_placed_counts_as_no_update_before_its_start() {
    let sd = crate::tests::card("store-luma-waits");
    sd.write_all("/boot.firm", b"placed").unwrap();
    write_note(sd.as_ref(), "run\t\tLuma3DS\tboot.firm\tv2.4.1\t2099-01-01\t5\n+\t/boot.firm\n");
    let made = Made { name: "Luma3DS", version: "v2.4.1", ids: "", files: "/boot.firm", details: String::new() };
    let mut bench = placed_over(sd, &[made], &[], &unchecked());
    let mut run = |minor| {
        let version = Version { major: 2, minor, micro: 0 };
        let luma = Luma { name: "Luma3DS".into(), version, ..Luma::default() };
        bench.fake.loader.lock().unwrap().luma = Some(luma);
        bench.nav.titles.reload_homebrew();
        settle(&mut bench);
        let (row, ..) = in_titles(&mut bench);
        ((row.detail, row.tone), bench.nav.titles.outdated_homebrew())
    };
    assert_eq!(run(3), (("2.3.0".into(), Tone::Plain), Some(0)));
    assert_eq!(run(5), (("2.5.0".into(), Tone::Plain), Some(0)));
}

#[test]
fn a_version_and_a_standing_are_each_marked_by_what_tells_them() {
    let release = Release { version: "v2.4.1".into(), ..Release::default() };
    let marks = |source: Told, judge: Told, readiness: Option<Readiness>| {
        let found = Found {
            release: 0,
            proofs: vec![Proof::Title(ANVIL)],
            standing: Age::Current,
            version: Some("v2.4.1".into()),
            source,
            judge,
            is_shared: false,
            is_told: false,
            readiness,
        };
        let standing = server::store::Standing::Installed;
        let shown =
            detail(StoreApp { place: 0, release: &release, standing, found: Some(&found) }, DateFormat::default());
        let notes = group(Label::GroupNotes, Vec::new());
        let page = groups(&shown, Vec::new(), More { notes, before: None, wiki: None });
        let facts = page.into_iter().flat_map(|group| group.facts).filter(|fact| fact.value.ends_with(MARK));
        (shown.is_recorded, shown.is_standing_recorded, facts.map(|fact| fact.label).collect::<Vec<_>>())
    };
    let none: Vec<String> = Vec::new();
    assert_eq!(marks(Told::Title, Told::Title, None), (false, false, none));
    assert_eq!(marks(Told::Record, Told::Title, None), (true, false, vec!["Installed".into()]));
    assert_eq!(marks(Told::File, Told::Record, None), (false, true, vec!["Status".into()]));
    assert_eq!(marks(Told::Record, Told::Record, None).2, ["Installed", "Status"]);
    let without_files = marks(Told::Record, Told::Record, Some(Readiness::NoFiles));
    assert_eq!(without_files, (true, false, vec!["Installed".into()]), "missing files are read");
}

#[test]
fn the_card_names_the_copy_that_tells() {
    let release = Release { version: "v2.4.1".into(), ..Release::default() };
    let named = |proofs: Vec<Proof>| {
        let found = Found {
            release: 0,
            proofs,
            standing: Age::Current,
            version: None,
            source: Told::File,
            judge: Told::File,
            is_shared: false,
            is_told: false,
            readiness: None,
        };
        let standing = server::store::Standing::Installed;
        let app = StoreApp { place: 0, release: &release, standing, found: Some(&found) };
        detail(app, DateFormat::default()).found
    };
    let (title, file) = (Proof::Title(ANVIL), |path: &str| Proof::Path(path.into()));
    let (payload, boot) = (file("/luma/payloads/a.firm"), file("/boot.firm"));
    let shown = |path: &str| Some(Place::File(path.into()));
    assert_eq!(named(vec![title.clone(), payload.clone()]), Some(Place::Title(format!("{ANVIL:016X}"))));
    assert_eq!(named(vec![payload.clone(), title]), shown("/luma/payloads/a.firm"));
    // The Luma3DS that runs came from its own file.
    assert_eq!(named(vec![Proof::Running, payload.clone(), boot]), shown("/boot.firm"));
    assert_eq!([vec![Proof::Running, payload], vec![Proof::Running]].map(named), [None, None]);
}

#[test]
fn a_sheet_marks_the_record_and_a_job_starts_from_what_was_read() {
    let row_after = |bench: &mut Bench, label: &str| {
        run(bench, label);
        finish(bench);
        bench.app.state.finished_installs().pop().unwrap().versions.text(Language::DEFAULT)
    };
    let mut recorded = anvil_at("store-recorded-sheet", "");
    option(&mut recorded, "Update");
    assert_eq!(prompt(&mut recorded).name, "Anvil Backup 2.4.1", "it cannot mark the old one");
    assert_eq!(value(&page(&mut recorded), "Installed"), Some(format!("2.4.0 · {MARK}").as_str()));
    recorded.press(Key::B);
    assert_eq!(row_after(&mut recorded, "Update"), "2.4.1");
    assert_eq!(row_after(&mut anvil_at("store-told-sheet", "2.4.0"), "Update"), "2.4.0 → 2.4.1");
    // Neither a changed file nor its note tells a version.
    let sd = crate::tests::card("store-changed-sheet");
    sd.mkdirs("/3ds/lantern").unwrap();
    sd.write_all(LANTERN, b"placed").unwrap();
    write_note(sd.as_ref(), &format!("run\t\tLantern Sync\tlantern.3dsx\t1.1.0\t2097-01-01\t5\n+\t{LANTERN}\n"));
    sd.write_all(LANTERN, b"another").unwrap();
    let mut changed = placed_over(sd, &[lantern("")], &[("lantern.3dsx", b"new")], &unchecked());
    let StoreItem::App(shown) = card(&mut changed) else { panic!("not an app") };
    assert_eq!((shown.standing, shown.installed.as_str()), (Standing::Update, ""));
    assert_eq!(row_after(&mut changed, "Update"), "1.2.0");
}
