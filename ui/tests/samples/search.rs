//! Titles and Files narrowed by a search.

use ui::lang::Label;
use ui::model::FileKind::Package;
use ui::model::{
    Bottom, BottomScreen, FileEntry, FileKind, FileList, Focus, Key, List, Storage, TitleFilter, TitleLine, TitleList,
    Tone, Top, TopScreen,
};
use ui::screens::title_pills_rest;

use super::browse::{SD, screen};
use super::browse_bottom::{files, package_panel};
use super::lists::{NAMES, detail, lone, title_panel, title_rows, titles_bottom};
use super::{language, own, text};

/// A short search, a long one, and one matching nothing.
const SHORT: &str = "an";
const LONG: &str = "island villa new day island villa new day";
const NONE: &str = "zebra";
/// The games whose names hold both words of `SHORT`.
const FOUND: [usize; 4] = [0, 3, 4, 7];
const FILES: [(FileKind, &str, &str); 5] = [
    (Package, "Island Villa - New Day (Europe).cia", "1.4 GB"),
    (Package, "Checkpoint.cia", "2.1 MB"),
    (Package, "FBI.cia", "1.9 MB"),
    (Package, "kgb.cia", "1.2 MB"),
    (Package, "Quarry Hunters 4 Ultimate (Europe) [Decrypted].cia", "2.7 GB"),
];

/// A searched list's bottom line: B clears, L+R changes.
fn clearing(open: bool) -> Vec<ui::model::Hint> {
    let options = open.then(|| ui::model::Hint::new(vec![Key::A], text(Label::ControlOptions)));
    let clear = ui::model::Hint::new(vec![Key::B], text(Label::ControlClearSearch));
    let search = ui::model::Hint::chord(vec![Key::L, Key::R], text(Label::ControlSearch));
    options.into_iter().chain([clear, search]).collect()
}

/// The Titles list after a search found `names`.
fn titles_top(search: &str, names: &[(&str, &str)]) -> TopScreen {
    let section = TitleLine::Section { name: text(Label::SectionGames), count: names.len() };
    let rows: Vec<TitleLine> = [section].into_iter().chain(title_rows(names, true)).collect();
    let found = names.len();
    let counts = [found, found, 0, 0, 0, 0, 0];
    let counts = if found == 0 { [0; 7] } else { counts };
    let total = if found == 0 { 0 } else { found + 1 };
    let rows = if found == 0 { Vec::new() } else { rows };
    let shift = title_pills_rest(language().locale(), &counts, TitleFilter::All, (search, ""), 0);
    let body = TitleList {
        search: own(search),
        summary: own("6.4 GB"),
        empty: text(Label::EmptyNoMatch),
        filter: TitleFilter::All,
        shift,
        focus: Focus::None,
        counts,
        rows: List { cursor: (found > 0).then_some(1), rows, first: 0, total },
    };
    TopScreen { hints: clearing(found > 0), ..lone(Top::Titles(body)) }
}

fn titles_card(has_item: bool) -> BottomScreen {
    let item = has_item.then(|| detail(NAMES[FOUND[0]].0));
    let position = own(if has_item { "1 of 4" } else { "" });
    titles_bottom(ui::model::TitlePanel { is_searched: true, position, ..title_panel(item) })
}

/// The Files list after a search found `rows`.
fn files_top(search: &str, rows: &[(FileKind, &str, &str)]) -> TopScreen {
    let entry = |(kind, name, meta): &(FileKind, &str, &str)| FileEntry {
        kind: *kind,
        name: own(name),
        meta: own(meta),
        date: String::new(),
        is_marked: false,
    };
    let rows: Vec<FileEntry> = rows.iter().map(entry).collect();
    let items = ui::lang::Language::DEFAULT.locale().counted(Label::CountItems, rows.len());
    let list = FileList {
        search: own(search),
        crumbs: vec![own("SD card"), own("cias")],
        summary: format!("{items} · Name ↑"),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: Some(Storage { free: SD.0, total: SD.1 }),
        focus: Focus::None,
        has_ticks: true,
        rows: List { cursor: (!rows.is_empty()).then_some(3), first: 0, total: rows.len(), rows },
    };
    let mut shown = screen(list);
    shown.hints = {
        let open = rows_found(&shown).then(|| ui::model::Hint::new(vec![Key::A], own("Actions")));
        let clear = ui::model::Hint::new(vec![Key::B], text(Label::ControlClearSearch));
        let search = ui::model::Hint::chord(vec![Key::L, Key::R], text(Label::ControlSearch));
        open.into_iter().chain([clear, search]).collect()
    };
    shown
}

fn rows_found(screen: &TopScreen) -> bool {
    matches!(&screen.body, Top::Files(list) if !list.rows.rows.is_empty())
}

fn files_card() -> BottomScreen {
    let Bottom::FilePanel(mut panel) = package_panel() else { panic!() };
    panel.is_searched = true;
    if let Some(item) = &mut panel.item {
        item.position = own("4 of 5");
    }
    files(Bottom::FilePanel(panel))
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let names: Vec<(&str, &str)> = FOUND.iter().map(|i| NAMES[*i]).collect();
    vec![
        ("titles-list-search", titles_top(SHORT, &names)),
        ("titles-list-search-long", titles_top(LONG, &names[..1])),
        ("titles-list-search-none", titles_top(NONE, &[])),
        ("browse-search", files_top("cia", &FILES)),
        ("browse-search-long", files_top("island villa new day europe cia", &FILES[..1])),
        ("browse-search-none", files_top(NONE, &[])),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-search", titles_card(true)),
        ("titles-panel-search-none", titles_card(false)),
        ("browse-panel-search", files_card()),
        ("browse-panel-search-none", {
            let Bottom::FilePanel(panel) = package_panel() else { panic!() };
            let panel =
                ui::model::FilePanel { item: None, primary: None, status: String::new(), is_searched: true, ..panel };
            files(Bottom::FilePanel(panel))
        }),
    ]
}
