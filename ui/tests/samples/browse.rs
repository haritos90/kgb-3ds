//! The Files samples: the list above, controls below.

use ui::lang::Label;
use ui::model::FileKind::{Archive, Folder, Other, Package, Picture, Text};
use ui::model::{FileEntry, FileKind, FileList, Focus, Hint, Key, List, Storage, Tone, Top, TopScreen};

use super::dates;
use super::{GB, LONG_FILE, own, status, text};

/// A row's kind, name, and size or count.
type Row = (FileKind, &'static str, &'static str);

const CIAS: [Row; 9] = [
    (Folder, "old", "3 items"),
    (Folder, "updates", "5 items"),
    (Package, "Island Villa - New Day (Europe).cia", "1.4 GB"),
    (Package, "Checkpoint.cia", "2.1 MB"),
    (Package, "FBI.cia", "1.9 MB"),
    (Package, "kgb.cia", "1.2 MB"),
    (Archive, "Luma3DS v13.3.zip", "1.1 MB"),
    (Package, "Quarry Hunters 4 Ultimate (Europe) [Decrypted].cia", "2.7 GB"),
    (Text, "notes.txt", "2 KB"),
];
pub const THEME: &str = "Sleeping Giants Valley Theme by Example__Maker (10020).7z";
const THEMES: [Row; 9] = [
    (Folder, "Cragbeast", "6 items"),
    (Folder, "Pixel Quest", "4 items"),
    (Folder, "Orange Menu", "5 items"),
    (Archive, "17694r2.zip", "1.8 MB"),
    (Archive, "5985.zip", "2.2 MB"),
    (Picture, "Preview.png", "96 KB"),
    (Text, "Readme.txt", "1 KB"),
    (Archive, THEME, "41.2 MB"),
    (Other, "bgm.bcstm", "3.4 MB"),
];
const THEMES_BY_SIZE: [Row; 9] = [
    (Folder, "Cragbeast", "6 items"),
    (Folder, "Pixel Quest", "4 items"),
    (Folder, "Orange Menu", "5 items"),
    (Archive, THEME, "41.2 MB"),
    (Other, "bgm.bcstm", "3.4 MB"),
    (Archive, "5985.zip", "2.2 MB"),
    (Archive, "17694r2.zip", "1.8 MB"),
    (Other, "bgm.ogg", "1.2 MB"),
    (Picture, "Preview.png", "96 KB"),
];
const PHOTOS: [Row; 9] = [
    (Picture, "HNI_0003.JPG", "158 KB"),
    (Picture, "HNI_0004.JPG", "149 KB"),
    (Picture, "HNI_0005.JPG", "164 KB"),
    (Picture, "HNI_0006.JPG", "171 KB"),
    (Picture, "HNI_0007.JPG", "182 KB"),
    (Picture, "HNI_0008.JPG", "190 KB"),
    (Picture, "HNI_0009.JPG", "177 KB"),
    (Picture, "HNI_0010.JPG", "201 KB"),
    (Picture, "screenshot top 2026-11-20.png", "64 KB"),
];
const CAMERA: [Row; 9] = [
    (Picture, "HNI_0003.MPO", "406 KB"),
    (Picture, "HNI_0004.MPO", "389 KB"),
    (Picture, "HNI_0005.JPG", "164 KB"),
    (Picture, "HNI_0006.MPO", "412 KB"),
    (Picture, "HNI_0007.MPO", "398 KB"),
    (Picture, "HNI_0008.MPO", "421 KB"),
    (Picture, "HNI_0009.MPO", "407 KB"),
    (Picture, "HNI_0010.MPO", "415 KB"),
    (Picture, "HNI_0011.MPO", "402 KB"),
];
const ROMS: [Row; 5] = [
    (Folder, "Disc Games", "14 items"),
    (Folder, "gba", "62 items"),
    (Archive, "Game Boy Advance set.7z", "412.6 MB"),
    (Archive, "Homebrew pack 2026.rar", "38.0 MB"),
    (Text, "readme.txt", "2 KB"),
];
const LONG_ROWS: [Row; 9] = [
    (Folder, "Moonlit Keep - Symphony of the Dusk (USA) soundtrack, manuals and box art scans", "1023 items"),
    (Package, LONG_FILE, "1023.9 MB"),
    (Archive, "A_name_without_any_spaces_that_keeps_going_past_the_right_edge_of_the_screen.tar.gz", "560.3 MB"),
    (Picture, "Screenshot of the top screen taken on 26 November 2026 at 13.12.44.png", "64 KB"),
    (Text, "Wide words keep going Wide words keep going Wide words keep going.txt", "2 KB"),
    (Package, "FBI.cia", "1.9 MB"),
    (Folder, "old", "3 items"),
    (Other, "save.sav", "128.0 KB"),
    (Other, "x", "1 B"),
];
const DATES: [&str; 9] = [
    "{2026-01-02} 09:05",
    "{2026-09-28} 20:08",
    "{2026-11-11} 11:11",
    "{2026-11-24} 09:15",
    "{2026-11-25} 14:02",
    "{2026-11-26} 13:12",
    "{2026-03-07} 07:30",
    "{2026-10-19} 23:59",
    "{2026-06-01} 00:00",
];

/// What a sample shows of a folder.
struct Folded {
    crumbs: &'static [&'static str],
    summary: &'static str,
    rows: &'static [Row],
    cursor: usize,
    marked: &'static [usize],
    focus: Focus,
    /// Rows above the first one shown, and rows in all.
    first: usize,
    total: usize,
}

impl Folded {
    fn list(&self) -> FileList {
        let entry = |(i, (kind, name, meta)): (usize, &Row)| FileEntry {
            kind: *kind,
            name: own(name),
            meta: own(meta),
            date: String::new(),
            is_marked: self.marked.contains(&i),
        };
        let rows: Vec<FileEntry> = self.rows.iter().enumerate().map(entry).collect();
        let selecting = self.summary.contains("selected") || self.summary.contains("first");
        FileList {
            search: String::new(),
            crumbs: self.crumbs.iter().map(|crumb| own(crumb)).collect(),
            summary: own(self.summary),
            summary_tone: if selecting { Tone::Accent } else { Tone::Muted },
            is_busy: false,
            storage: Some(Storage { free: SD.0, total: SD.1 }),
            focus: self.focus,
            has_ticks: true,
            rows: List {
                cursor: (!rows.is_empty()).then_some(self.cursor),
                rows,
                first: self.first,
                total: self.total,
            },
        }
    }

    fn screen(&self) -> TopScreen {
        screen(self.list())
    }
}

pub(super) fn screen(list: FileList) -> TopScreen {
    TopScreen {
        status: status(),
        hints: line(&list),
        body: Top::Files(list),
        has_tabs: true,
        screenshot: None,
        held: None,
    }
}

/// A, B and a search chord; shelves and menus: none.
pub(super) fn line(list: &FileList) -> Vec<Hint> {
    let is_shelf =
        list.rows.rows.iter().any(|entry| matches!(entry.kind, FileKind::Card | FileKind::Nand | FileKind::GameCard));
    let open_hint = Some(Hint::new(vec![Key::A], own(if is_shelf { "Open" } else { "Actions" })));
    let back = if list.search.is_empty() { "Back" } else { "Clear search" };
    let back_hint = (list.crumbs.len() > 1 || !list.search.is_empty()).then(|| Hint::new(vec![Key::B], own(back)));
    let search = Hint::chord(vec![Key::L, Key::R], text(Label::ControlSearch));
    let search = (!is_shelf && list.focus == Focus::None).then_some(search);
    open_hint.into_iter().chain(back_hint).chain(search).collect()
}

pub(super) const SD: (u64, u64) = ((76.4 * GB) as u64, 127_951_601_664);

const CIAS_AT: Folded = Folded {
    crumbs: &["SD card", "cias"],
    summary: "12 items · Name ↑",
    rows: &CIAS,
    cursor: 5,
    marked: &[3],
    focus: Focus::None,
    first: 0,
    total: 12,
};
const THEMES_AT: Folded = Folded {
    crumbs: &["SD card", "Themes"],
    summary: "10 items · Name ↑",
    rows: &THEMES,
    cursor: 7,
    marked: &[],
    focus: Focus::None,
    first: 0,
    total: 10,
};

/// The list with its two columns set by `column`.
fn columns(column: impl Fn(usize, &mut FileEntry)) -> TopScreen {
    let mut list = CIAS_AT.list();
    list.rows.rows.iter_mut().enumerate().for_each(|(i, entry)| column(i, entry));
    screen(list)
}

/// Every top screen of the Files samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let deep = &["SD card", "roms", "Disc Games", "Moonlit Keep - Symphony of the Dusk", "Disc 1"];
    let dated = |i: usize, entry: &mut FileEntry| entry.date = dates::with(DATES[i]);
    let bare = |_: usize, entry: &mut FileEntry| entry.meta.clear();
    vec![
        ("browse", CIAS_AT.screen()),
        (
            "browse-actions",
            Folded { summary: "2 selected · 3.3 MB", marked: &[3, 5], focus: Focus::Item, ..CIAS_AT }.screen(),
        ),
        ("browse-actions-one", Folded { marked: &[], focus: Focus::Item, ..CIAS_AT }.screen()),
        ("browse-new", Folded { marked: &[], focus: Focus::List, ..CIAS_AT }.screen()),
        (
            "browse-view",
            Folded {
                summary: "10 items · Size ↓", rows: &THEMES_BY_SIZE, cursor: 3, focus: Focus::List, ..THEMES_AT
            }
            .screen(),
        ),
        ("browse-properties", Folded { focus: Focus::Item, ..THEMES_AT }.screen()),
        (
            "browse-delete",
            Folded { summary: "2 selected · 4.0 MB", cursor: 4, marked: &[3, 4], focus: Focus::Item, ..THEMES_AT }
                .screen(),
        ),
        (
            "browse-picture",
            Folded {
                crumbs: &["SD card", "DCIM", "100NIN03"],
                rows: &PHOTOS,
                cursor: 4,
                marked: &[],
                first: 2,
                ..CIAS_AT
            }
            .screen(),
        ),
        (
            "browse-camera",
            Folded {
                crumbs: &["SD card", "DCIM", "100NIN03"],
                rows: &CAMERA,
                cursor: 6,
                marked: &[],
                first: 2,
                ..CIAS_AT
            }
            .screen(),
        ),
        (
            "browse-repack",
            Folded {
                crumbs: &["SD card", "roms"],
                summary: "5 items · Size ↓",
                rows: &ROMS,
                cursor: 2,
                marked: &[],
                focus: Focus::None,
                first: 0,
                total: 5,
            }
            .screen(),
        ),
        ("browse-dates", columns(dated)),
        (
            "browse-dates-unknown",
            columns(|i, entry| entry.date = if entry.kind == Folder { own("--") } else { dates::with(DATES[i]) }),
        ),
        ("browse-names", columns(bare)),
        ("browse-dates-only", columns(|i, entry| (bare(i, entry), dated(i, entry)).1)),
        (
            "browse-empty",
            Folded { crumbs: &["SD card", "new"], summary: "0 items", rows: &[], total: 0, ..CIAS_AT }.screen(),
        ),
        (
            "browse-long",
            Folded {
                crumbs: deep,
                summary: "214 items · Date ↓",
                rows: &LONG_ROWS,
                cursor: 1,
                marked: &[1, 2],
                focus: Focus::None,
                first: 96,
                total: 214,
            }
            .screen(),
        ),
        ("browse-long-dates", {
            let mut file_list = Folded { crumbs: deep, rows: &LONG_ROWS, first: 3, total: 214, ..CIAS_AT }.list();
            file_list.rows.rows.iter_mut().enumerate().for_each(|(i, entry)| dated(i, entry));
            screen(file_list)
        }),
    ]
}
