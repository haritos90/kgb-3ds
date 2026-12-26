//! Made-up apps in every standing, narrowed and ordered.

use std::cell::Cell;

use super::*;
use crate::games::tests::fixture::MARKED;
use crate::homebrew::tests::app;
use crate::period::NEWS_KEPT;
use crate::time::DAY_SECONDS;
use crate::titles::found::{Proof, Source};

/// Name, day, author, categories and stars of each app.
type Row = (&'static str, &'static str, &'static str, &'static str, Option<u32>);

/// 2026-11-20, when the console reads the table.
const NOW: u64 = 1_795_132_800;

const ROWS: [Row; 7] = [
    ("Anvil Backup", "2026-08-03", "Dara Quill", "utility|save-tool", Some(211)),
    ("Kestrel Chess", "2024-12-05", "Pia Marsh", "game", Some(86)),
    ("Ember Player", "2026-11-12", "Tomas Velde", "media", Some(14762)),
    ("Gem Quest", "", "Kestrel Labs", "game", None),
    ("Harbor Sync", "2025-09-14", "Ivo Penn", "utility", Some(612)),
    ("Ion Sketch", "2026-11-24", "Lena Brook", "media", Some(7)),
    ("dune racer 3D", "2026-10-02", "Mira Alder", "game", Some(1240)),
];

fn table(rows: &[Row]) -> Arc<Releases> {
    let releases = rows.iter().map(|(name, day, author, categories, stars)| Release {
        author: (*author).into(),
        categories: categories.split('|').map(String::from).collect(),
        stars: *stars,
        ..app(name, "v1.0", day)
    });
    Arc::new(Releases { releases: releases.collect(), skipped: 0 })
}

fn installed(release: usize, standing: Age) -> Installed {
    Installed {
        release,
        proofs: vec![Proof::Title(release as u64)],
        standing,
        version: Some("1.0.0".into()),
        source: Source::File,
        judge: Source::File,
        is_shared: false,
        is_told: false,
        readiness: None,
    }
}

/// The table; Ion and Ember joined a day ago.
fn joined() -> Arc<Releases> {
    let mut releases = (*table(&ROWS)).clone();
    [2, 5].iter().for_each(|at| releases.releases[*at].added = Some(NOW - DAY_SECONDS));
    Arc::new(releases)
}

/// Anvil is outdated, Ember and Harbor are here, Ion new.
fn apps() -> Apps {
    let found = vec![installed(0, Age::Outdated), installed(2, Age::Current), installed(4, Age::Unknown)];
    Apps::new(&joined(), NOW, found)
}

fn names(apps: &Apps, view: &View) -> Vec<String> {
    apps.narrow(view).shown.iter().map(|place| apps.app(*place).unwrap().release.name.clone()).collect()
}

/// How many apps each filter of the section keeps.
fn counts(apps: &Apps, view: &View) -> [usize; 4] {
    let counts = apps.narrow(view).counts;
    [Filter::All, Filter::Installed, Filter::Updates, Filter::New].map(|filter| counts.of(filter))
}

#[test]
fn every_app_has_its_standing_and_each_filter_counts_its_own() {
    let apps = apps();
    let standings: Vec<Standing> = (0..7).map(|place| apps.app(place).unwrap().standing).collect();
    let [absent, installed] = [Standing::Absent, Standing::Installed];
    assert_eq!(standings, [Standing::Update, absent, installed, absent, installed, Standing::New, absent]);
    assert_eq!(apps.app(4).unwrap().found.unwrap().release, 4);
    assert!(apps.app(5).unwrap().found.is_none() && apps.app(7).is_none());
    let filters = [(Filter::All, 7), (Filter::Installed, 3), (Filter::Updates, 1), (Filter::New, 1)];
    for (filter, kept) in filters {
        let view = View { filter, ..View::default() };
        assert_eq!((names(&apps, &view).len(), counts(&apps, &view)), (kept, [7, 3, 1, 1]), "{filter:?}");
    }
    assert_eq!(names(&apps, &View { filter: Filter::New, ..View::default() }), ["Ion Sketch"]);
}

#[test]
fn essentials_are_kept_whether_here_or_not() {
    let rows = [("Anvil Backup", "", "", "utility|essential", None), ("Dune Racer 3D", "", "", "game", None)];
    let rows = [rows[0], rows[1], ("Loader", "", "", "essential", None)];
    let apps = Apps::new(&table(&rows), NOW, vec![installed(0, Age::Outdated)]);
    let view = View { filter: Filter::Essentials, ..View::default() };
    assert_eq!(names(&apps, &view), ["Anvil Backup", "Loader"]);
    let counted = apps.narrow(&View::default()).counts;
    assert_eq!((counted.of(Filter::Essentials), counted.of(Filter::Updates)), (2, 1));
    let unmarked = Apps::unmarked(&table(&rows));
    assert_eq!(names(&unmarked, &view).len(), 2, "known before the titles are");
}

#[test]
fn a_category_narrows_the_counts_and_keeps_every_category_countable() {
    let apps = apps();
    let media = View { category: Some("media".into()), ..View::default() };
    assert_eq!((names(&apps, &media).len(), counts(&apps, &media)), (2, [2, 1, 0, 1]));
    let categories = |view: &View| {
        let narrowed = apps.narrow(view);
        (narrowed.every, narrowed.categories)
    };
    let all = [("game", 3), ("media", 2), ("save-tool", 1), ("utility", 2)].map(|(name, n)| (name.to_string(), n));
    assert_eq!(categories(&media), (7, all.to_vec()));
    let installed = categories(&View { filter: Filter::Installed, text: "em".into(), ..media });
    assert_eq!(installed, (1, vec![("media".to_string(), 1)]), "after the filter and the search");
    assert!(names(&apps, &View { category: Some("gone".into()), ..View::default() }).is_empty());
}

#[test]
fn a_search_is_asked_once_for_each_app_however_many_filters_count() {
    let (apps, asked) = (apps(), Cell::new(0));
    let is_found = |release: &Release| {
        asked.set(asked.get() + 1);
        release.author.contains('a')
    };
    let narrowed = apps.narrow_by(&View { filter: Filter::Installed, ..View::default() }, is_found);
    assert_eq!((narrowed.shown.len(), narrowed.counts.of(Filter::All)), (2, 6));
    assert_eq!(asked.get(), ROWS.len());
}

#[test]
fn a_search_finds_names_and_authors_and_counts_follow_it() {
    let apps = apps();
    let search = |text: &str| View { text: text.into(), ..View::default() };
    assert_eq!(names(&apps, &search("kestrel")), ["Kestrel Chess", "Gem Quest"], "without stars, last");
    assert_eq!(names(&apps, &search(" QUILL  anvil ")), ["Anvil Backup"], "words from either, in any order");
    assert_eq!(names(&apps, &search("émber")), ["Ember Player"], "accents fold away");
    assert_eq!(counts(&apps, &search("em")), [2, 1, 0, 0]);
    let both = View { category: Some("game".into()), ..search("e") };
    assert_eq!(counts(&apps, &both), [3, 0, 0, 0]);
    assert_eq!(counts(&apps, &search("zebra")), [0; 4]);
}

#[test]
fn orders_turn_and_apps_without_the_value_stay_last() {
    let apps = apps();
    let sorted = |key, is_descending| names(&apps, &View { sort: Sort { key, is_descending }, ..View::default() });
    let names = ["Anvil Backup", "dune racer 3D", "Ember Player", "Gem Quest", "Harbor Sync", "Ion Sketch"];
    assert_eq!(sorted(SortKey::Name, false)[..6], names, "letters of either case together");
    assert_eq!(sorted(SortKey::Name, true)[1..], names.map(String::from).into_iter().rev().collect::<Vec<_>>());
    let stars = ["Ember Player", "dune racer 3D", "Harbor Sync", "Anvil Backup", "Kestrel Chess", "Ion Sketch"];
    let days = ["Ion Sketch", "Ember Player", "dune racer 3D", "Anvil Backup", "Harbor Sync", "Kestrel Chess"];
    for (key, falling) in [(SortKey::Stars, stars), (SortKey::Newest, days)] {
        assert_eq!(
            (&sorted(key, true)[..6], sorted(key, true)[6].as_str()),
            (&falling.map(String::from)[..], "Gem Quest")
        );
        let mut rising = falling.map(String::from);
        rising.reverse();
        assert_eq!((&sorted(key, false)[..6], sorted(key, false)[6].as_str()), (&rising[..], "Gem Quest"));
    }
}

#[test]
fn a_value_is_read_once_for_each_app() {
    let apps = apps();
    let read = Cell::new(0);
    for is_descending in [false, true] {
        let mut listed: Vec<Listed> = apps.listed().collect();
        read.set(0);
        rank(&mut listed, is_descending, |release| {
            read.set(read.get() + 1);
            release.stars.map(u64::from)
        });
        assert_eq!((read.get(), listed.last().unwrap().release.name.as_str()), (ROWS.len(), "Gem Quest"));
    }
}

#[test]
fn names_go_by_their_first_letter_or_digit() {
    let row = |name| (name, "2026-05-01", "", "", Some(5));
    let mut marked = MARKED;
    marked.reverse();
    let apps = Apps::new(&table(&marked.map(row)), NOW, Vec::new());
    let sorted = |key, is_descending| names(&apps, &View { sort: Sort { key, is_descending }, ..View::default() });
    assert_eq!(sorted(SortKey::Name, false), MARKED);
    assert_eq!(sorted(SortKey::Name, true), marked);
    assert_eq!(sorted(SortKey::Stars, true), MARKED, "alike in stars");
}

#[test]
fn apps_alike_in_the_value_go_by_name_whichever_way() {
    let row = |name| (name, "2026-05-01", "", "", Some(5));
    let apps = Apps::new(&table(&["Cobble", "alder", "Birch"].map(row)), NOW, Vec::new());
    for key in [SortKey::Stars, SortKey::Newest] {
        for is_descending in [false, true] {
            let view = View { sort: Sort { key, is_descending }, ..View::default() };
            assert_eq!(names(&apps, &view), ["alder", "Birch", "Cobble"], "{key:?} {is_descending}");
        }
    }
}

#[test]
fn a_reading_equals_another_of_the_same_table_and_standings() {
    let releases = joined();
    let one = Apps::new(&releases, NOW, vec![installed(2, Age::Current)]);
    assert_eq!(one, Apps::new(&releases, NOW + 1, vec![installed(2, Age::Current)]));
    assert_ne!(one, Apps::new(&releases, NOW, vec![installed(2, Age::Outdated)]));
    let later = NOW + NEWS_KEPT.as_secs();
    assert_ne!(one, Apps::new(&releases, later, vec![installed(2, Age::Current)]), "Ion is new no more");
    assert_ne!(one, Apps::new(&joined(), NOW, vec![installed(2, Age::Current)]), "another reading of the table");
    let gone = Apps::new(&releases, NOW, vec![installed(70, Age::Current)]);
    assert!(gone.narrow(&View::default()).counts.of(Filter::Installed) == 0, "a place past the table");
    assert!(Apps::default().is_empty() && !one.is_empty() && one.len() == ROWS.len());
}

/// Most bytes kept beside 411 apps, seventy of them here.
const KEPT_MAX_BYTES: usize = 14 << 10;

#[test]
fn what_is_kept_beside_the_table_stays_small() {
    let row = |at: usize| Release { categories: vec!["game".into()], ..app(&format!("App {at}"), "v1", "2026-05-01") };
    let releases = Arc::new(Releases { releases: (0..411).map(row).collect(), skipped: 0 });
    let path = |at: usize| Proof::Path(format!("/3ds/app-{at}/app.3dsx"));
    let found = (0..70).map(|at| Installed { proofs: vec![path(at)], ..installed(at * 5, Age::Current) }).collect();
    let apps = Apps::new(&releases, NOW, found);
    assert!(Arc::ptr_eq(&apps.releases, &releases), "one table, shared");
    let proofs = apps.found.iter().map(|found| {
        let paths = found.proofs.iter().map(|proof| if let Proof::Path(path) = proof { path.capacity() } else { 0 });
        found.proofs.capacity() * size_of::<Proof>() + paths.sum::<usize>()
    });
    let kept = apps.entries.capacity() * size_of::<Entry>() + apps.found.capacity() * size_of::<Installed>();
    let bytes = kept + proofs.sum::<usize>() + apps.narrow(&View::default()).shown.capacity() * size_of::<u16>();
    assert!(bytes <= KEPT_MAX_BYTES, "{bytes}");
}

#[test]
fn an_app_with_partial_files_alone_reads_as_not_installed() {
    let apps = apps();
    let without = apps.without(|name, found| {
        assert!(!found.proofs.is_empty());
        name == "Ember Player"
    });
    let of = |apps: &Apps, name: &str| {
        let at = (0..apps.len() as u16).find(|at| apps.app(*at).unwrap().release.name == name).unwrap();
        let app = apps.app(at).unwrap();
        (app.standing, app.found.is_some())
    };
    assert_eq!(of(&without, "Ember Player"), (Standing::Absent, false));
    assert_eq!(of(&without, "Anvil Backup"), (Standing::Update, true));
    let (before, after) = (counts(&apps, &View::default()), counts(&without, &View::default()));
    assert_eq!((after[0], after[1]), (before[0], before[1] - 1));
}

#[test]
fn an_app_whose_files_others_name_reads_as_not_installed() {
    let shared = |release| Installed { is_shared: true, version: None, ..installed(release, Age::Outdated) };
    let apps = Apps::new(&joined(), NOW, vec![shared(0), installed(2, Age::Current), shared(5)]);
    let of = |at| apps.app(at).map(|app| (app.standing, app.found.is_some()));
    assert_eq!([0, 2].map(of), [Some((Standing::Absent, false)), Some((Standing::Installed, true))]);
    assert_eq!(of(5), Some((Standing::New, false)));
    assert_eq!(counts(&apps, &View::default()), [7, 1, 0, 1]);
}

#[test]
fn the_files_of_other_apps_are_told_where_listed_and_where_found() {
    let mut releases = (*table(&ROWS)).clone();
    releases.releases.iter_mut().for_each(|release| release.files.clear());
    let files = [&["%3DSX%/anvil.3dsx"][..], &["/a/kestrel.nds", "%3DSX%/kestrel/"], &["/a/ember.nds"]];
    for (release, files) in releases.releases.iter_mut().zip(files) {
        release.files = files.iter().map(|file| (*file).into()).collect();
    }
    let proofs = |path: &str| vec![Proof::Title(1), Proof::Scanned(path.into())];
    let mine = Installed { proofs: proofs("/b/anvil.3dsx"), ..installed(0, Age::Current) };
    let other = Installed { proofs: proofs("/b/ember.nds"), ..installed(2, Age::Current) };
    let apps = Apps::new(&Arc::new(releases), NOW, vec![mine, other]);
    let told = apps.paths_of_others("Anvil Backup");
    assert_eq!(told, ["/a/kestrel.nds", "/3ds/kestrel", "/a/ember.nds", "/b/ember.nds"]);
}
