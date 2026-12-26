//! The Files samples on the touch screen.

use std::sync::Arc;

use ui::lang::Label;
use ui::model::FileKind::{Archive, Folder, Other, Package, Picture, Text};
use ui::model::{
    Acts, Bottom, BottomScreen, Cell, Choice, Command, Fact, FileInfo, FileKind, FilePanel, Grid, Key, Line, Mark,
    PanelEmpty, Preview, Prompt, Properties, Switch, Tab, Tone,
};
use ui::picture::Scale;

use super::dates;
use super::long_names::heading;
use super::picture;
use super::texts::{capital, text};
use super::{LONG_FILE, own};

pub(super) fn fact(label: &str, value: &str, tone: Tone) -> Fact {
    Fact { label: own(label), value: dates::with(value), tone, mark: None }
}

/// `detail` may hold `{YYYY-MM-DD}` days.
pub(super) fn info(kind: FileKind, name: &str, position: &str, detail: &str, facts: Vec<Fact>) -> FileInfo {
    FileInfo { kind, name: own(name), position: own(position), detail: dates::with(detail), facts, preview: None }
}

pub(super) fn panel(item: Option<FileInfo>, primary: Option<&str>) -> FilePanel {
    FilePanel {
        is_searched: false,
        item,
        can_go_up: true,
        primary: primary.map(own),
        is_primary_on: true,
        status: own("1 selected"),
        status_tone: Tone::Muted,
        mini_player: None,
        acts: Acts::All,
        clipboard: own("FBI.cia · Copy"),
        empty: PanelEmpty::Folder,
    }
}

pub(super) fn files(body: Bottom) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body, prompt: None, flow: None, held: None }
}

/// A sunrise over hills, as a decoded thumbnail.
fn sunrise() -> Preview {
    let (w, h) = (58usize, 44usize);
    let pixel = |i: usize| {
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        let hill = y > 28 + x.abs_diff(29) / 4;
        let (red, green, blue) = if hill { (23, 33, 43) } else { (242 - x * 2, 180 - y * 2, 75 + y * 4 + x) };
        (((red >> 3) << 11) | ((green >> 2) << 5) | (blue >> 3)) as u16
    };
    Preview { width: w, rows: (0..w * h).map(pixel).collect::<Arc<[u16]>>() }
}

const OPENS_MORE: [&str; 5] = ["Install", "Extract", "Convert", "New", "Search"];

fn cells(list: &[(&str, &str, bool, bool)]) -> Vec<Cell> {
    let cell = |(label, value, is_enabled, is_current): &(&str, &str, bool, bool)| Cell {
        label: own(label),
        value: own(value),
        is_enabled: *is_enabled,
        is_current: *is_current,
        opens_more: OPENS_MORE.contains(label),
        switch: None,
    };
    list.iter().map(cell).collect()
}

/// The app's Options for two ticked packages, row by row.
const ACTIONS: [(&str, &str, bool, bool); 16] = [
    ("Details", "", true, false),
    ("Open", "", false, false),
    ("Copy", "", true, false),
    ("Move", "", true, false),
    ("Delete", "", true, false),
    ("Paste here", "FBI.cia", true, false),
    ("Install", "2 packages", true, false),
    ("Extract", "", false, false),
    ("Rename", "", false, false),
    ("New", "", true, false),
    ("Go to folder", "", true, false),
    ("Refresh", "", true, false),
    ("Select all", "", true, false),
    ("Unselect all", "", true, false),
    ("Undo", "", true, false),
    ("Edit", "", false, false),
];

const VIEW: [(&str, &str, bool, bool); 4] = [
    ("Name", "", true, false),
    ("Size", "", true, true),
    ("Date", "", true, false),
    ("Order", "Descending ↓", true, false),
];

/// The app's View page: order, then switches.
fn view() -> Vec<Cell> {
    let switch = |(label, is_on): (&str, bool)| Cell {
        switch: Some(Switch { is_on, default: None }),
        ..cells(&[(label, "", true, false)]).remove(0)
    };
    let switches = [("Size column", true), ("Date column", true), ("Hidden items", false)].map(switch);
    cells(&VIEW).into_iter().chain(switches).collect()
}

/// One item's Options: `is_open` and `install` as its kind allows.
pub(super) fn one_item(is_open: bool, install: (&'static str, &'static str, bool)) -> Vec<Cell> {
    let mut list = ACTIONS;
    list[1].2 = is_open;
    list[6] = (install.0, install.1, install.2, false);
    list[8].2 = true;
    list[13].2 = false;
    cells(&list)
}

/// One text file's Options: the editor opens it too.
pub(super) fn text_item(install: (&'static str, &'static str, bool)) -> Vec<Cell> {
    let mut list = one_item(true, install);
    list[15].is_enabled = true;
    list
}

pub(super) fn grid(title: &str, note: &str, columns: usize, cells: Vec<Cell>, cursor: usize) -> BottomScreen {
    files(Bottom::Grid(Grid { title: own(title), note: own(note), columns, cells, cursor }))
}

fn archive_facts() -> Vec<Fact> {
    vec![fact("Contains", "14 files", Tone::Plain), fact("Unpacked", "96.0 MB", Tone::Plain)]
}

/// A package's card, as the app builds it.
fn part_facts(part: (&str, &str, Tone), title: &str, version: &str, installed: (&str, Tone)) -> Vec<Fact> {
    let first = Fact { mark: Some(Mark { letter: own(part.0), tone: part.2 }), ..fact(part.1, title, Tone::Plain) };
    vec![first, fact("Version", version, Tone::Plain), fact("Installed", installed.0, installed.1)]
}

fn older_install() -> Vec<Fact> {
    part_facts(("B", "Base", Tone::Warn), "KGB", "0.15.0", ("0.13.0", Tone::Warn))
}

fn package_sample(name: &str, position: &str, detail: &str, facts: Vec<Fact>) -> BottomScreen {
    files(Bottom::FilePanel(panel(Some(info(Package, name, position, detail, facts)), Some("Install"))))
}

/// Cards of every part, a ticket and a cartridge image.
fn parts() -> Vec<(&'static str, BottomScreen)> {
    let update_name = "Quarry Hunters 4 Ultimate Update (Europe).cia";
    let base = part_facts(("B", "Base", Tone::Good), "KGB", "0.15.0", ("0.15.0", Tone::Plain));
    let update =
        part_facts(("U", "Update · EUR", Tone::Warn), "Quarry Hunters 4 Ultimate", "1.1.0", ("1.0.0", Tone::Warn));
    let dlc = part_facts(
        ("D", "DLC · USA", Tone::Muted),
        "Dash Karts 7 Course Pack",
        "1.0.0",
        ("Not installed", Tone::Muted),
    );
    let dsiware = vec![
        fact("DSiWare", "Sketch Studio", Tone::Plain),
        fact("Version", "1.0.0", Tone::Plain),
        fact("Installed", "Not installed", Tone::Muted),
    ];
    let unversioned = part_facts(("B", "Base", Tone::Good), "Checkpoint", "—", ("—", Tone::Plain));
    let ticket = vec![fact("Ticket", "Checkpoint", Tone::Plain), fact("Installed", "Not installed", Tone::Muted)];
    let cartridge = info(Package, IMAGE, "8 of 12", "1.0 GB · {2026-11-12}, 20:15", Vec::new());
    let cartridge = FileInfo { facts: vec![fact("Type", "Cartridge image", Tone::Plain)], ..cartridge };
    let cartridge_panel =
        Bottom::FilePanel(FilePanel { status: String::new(), ..panel(Some(cartridge), Some("To CIA")) });
    let refused = |cause: &str, way_out: &str| {
        let lines = [(cause, Tone::Plain), (way_out, Tone::Muted)];
        asking(cartridge_panel.clone(), prompt("Cannot convert", IMAGE, &lines, Vec::new(), None))
    };
    // An encrypted image names GodMode9's steps too.
    let [cause, fix] = [Label::ErrorImageEncrypted, Label::FixDecryptImage].map(capital);
    let way = text(Label::PromptDecryptSteps);
    let steps = [(cause.as_str(), Tone::Plain), (fix.as_str(), Tone::Muted), (way.as_str(), Tone::Muted)];
    let decrypt = asking(cartridge_panel.clone(), prompt("Cannot convert", IMAGE, &steps, Vec::new(), None));
    let mut options = one_item(false, ("Install", "", false));
    options[7] = Cell { label: own("Convert"), is_enabled: true, opens_more: true, ..options[7].clone() };
    vec![
        ("browse-panel-base", package_sample("kgb.cia", "6 of 12", "1.2 MB · {2026-11-26}, 13:12", base)),
        ("browse-panel-update", package_sample(update_name, "8 of 12", "48.3 MB · {2026-11-22}, 19:30", update)),
        (
            "browse-panel-dlc",
            package_sample("Dash Karts 7 Course Pack (USA).cia", "7 of 12", "6.1 MB · {2026-11-03}, 08:02", dlc),
        ),
        (
            "browse-panel-dsiware",
            package_sample("Sketch Studio.cia", "5 of 12", "9.8 MB · {2026-11-09}, 17:44", dsiware),
        ),
        (
            "browse-panel-unversioned",
            package_sample("Checkpoint.cia", "3 of 12", "1.2 MB · {2026-11-14}, 09:40", unversioned),
        ),
        ("browse-panel-ticket", package_sample("Checkpoint.tik", "4 of 12", "848 B · {2026-11-14}, 09:40", ticket)),
        ("browse-panel-cartridge", files(cartridge_panel.clone())),
        ("browse-grid-cartridge", grid("Options", IMAGE, 2, options, 7)),
        ("browse-ask-encrypted", decrypt),
        ("browse-ask-cia-too-large", refused("CIA over the 4 GiB file limit", "Use Install directly")),
    ]
}

const THEME: &str = super::browse::THEME;
const IMAGE: &str = super::convert::IMAGE;

fn properties(kind: FileKind, name: &str, position: &str, facts: Vec<Fact>) -> BottomScreen {
    files(Bottom::Properties(Properties { kind, name: own(name), position: own(position), facts }))
}

pub(super) fn asking(body: Bottom, prompt: Prompt) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body, prompt: Some(prompt.into()), flow: None, held: None }
}

pub(super) fn prompt(
    title: &str,
    name: &str,
    lines: &[(&str, Tone)],
    facts: Vec<Fact>,
    ok: Option<(Key, &str)>,
) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own(title),
        name: own(name),
        lines: lines.iter().map(|(text, tone)| Line::new(own(text), *tone)).collect(),
        cancel: Command::new(Key::B, own(if ok.is_some() { "Cancel" } else { "Back" })),
        facts,
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: ok.map(|(key, label)| Command::new(key, own(label))),
        is_dangerous: false,
        hint: String::new(),
    }
}

pub(super) fn package_panel() -> Bottom {
    let item = info(Package, "kgb.cia", "6 of 12", "1.2 MB · {2026-11-26}, 13:12", older_install());
    Bottom::FilePanel(panel(Some(item), Some("Install")))
}

pub(super) fn archive_panel() -> Bottom {
    let detail = "7z · 41.2 MB · {2026-11-24}, 09:15";
    let item = info(Archive, THEME, "8 of 10", detail, archive_facts());
    Bottom::FilePanel(FilePanel {
        status: String::new(),
        clipboard: String::new(),
        ..panel(Some(item), Some("Extract"))
    })
}

/// A camera's `.mpo` photo, viewable like any picture.
fn camera_panel() -> Bottom {
    let mut camera = info(Picture, "HNI_0009.MPO", "9 of 12", "407.2 KB · {2026-11-21}, 18:32", Vec::new());
    camera.facts = vec![fact("Size", "640 × 480", Tone::Plain), fact("Type", "JPEG", Tone::Plain)];
    camera.preview = Some(sunrise());
    Bottom::FilePanel(panel(Some(camera), Some("View")))
}

/// Every touch screen of the Files samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let not_installed = part_facts(("B", "Base", Tone::Muted), "Checkpoint", "3.7.4", ("Not installed", Tone::Muted));
    let checkpoint = info(Package, "Checkpoint.cia", "4 of 12", "2.1 MB · {2026-11-14}, 09:40", not_installed);
    let mut photo = info(Picture, "HNI_0007.JPG", "7 of 12", "182.4 KB · {2026-11-21}, 18:32", Vec::new());
    photo.facts = vec![fact("Size", "640 × 480", Tone::Plain), fact("Type", "JPEG", Tone::Plain)];
    photo.preview = Some(sunrise());
    let wide = vec![
        fact("Title", "Moonlit Keep - Symphony of the Dusk (USA) (Track 1) [Redump]", Tone::Plain),
        fact("Version", "1.0.1 build 2026.11.26", Tone::Plain),
        fact("Installed", "Not installed anywhere yet", Tone::Muted),
    ];
    let long_item = info(Other, LONG_FILE, "12 of 214", "560.3 MB · {2026-11-25}, 14:02 · Read only", wide);
    let long_panel = FilePanel {
        status: own("1024 selected · 38.6 GB in all"),
        clipboard: own("Moonlit Keep - Symphony of the Dusk (USA).bin · Move"),
        ..panel(Some(long_item), None)
    };
    let folders = vec![
        fact("Location", "/Themes", Tone::Plain),
        fact("Type", "7z archive", Tone::Plain),
        fact("Size", "41.2 MB", Tone::Plain),
        fact("Modified", "{2026-11-24}, 09:15", Tone::Plain),
        fact("Contains", "14 files", Tone::Plain),
        fact("Unpacked", "96.0 MB", Tone::Plain),
    ];
    let many = vec![
        fact("Location", "/Themes", Tone::Plain),
        fact("Contains", "2 files, 1 folder", Tone::Plain),
        fact("Size", "5.9 MB", Tone::Plain),
    ];
    let wide_facts: Vec<Fact> = folders
        .iter()
        .map(|folder| fact(&folder.label, &format!("{} {} {}", folder.value, folder.value, folder.value), Tone::Plain))
        .collect();
    let spaced = "A_name_without_any_spaces_that_keeps_going_past_the_right_edge_of_the_screen.tar.gz";
    let log_kind = vec![fact("Type", "LOG file", Tone::Plain)];
    let log = info(Text, "inspect.log", "3 of 9", "1.2 KB · {2026-11-25}, 14:31", log_kind);
    let goes = vec![fact("Goes to", "/3ds", Tone::Plain)];
    let homebrew = info(Package, "ftpd.3dsx", "2 of 5", "1.1 MB · {2026-11-17}, 10:02", goes);
    let kind = vec![fact("Type", "Homebrew", Tone::Plain)];
    let placed = info(Package, "ftpd.3dsx", "4 of 12", "1.1 MB · {2026-11-17}, 10:02", kind);
    vec![
        ("browse-panel", files(package_panel())),
        ("browse-panel-new", files(Bottom::FilePanel(panel(Some(checkpoint), Some("Install"))))),
        ("browse-panel-archive", files(archive_panel())),
        ("browse-panel-picture", files(Bottom::FilePanel(panel(Some(photo), Some("View"))))),
        ("browse-panel-camera", files(camera_panel())),
        (
            "browse-panel-empty",
            files(Bottom::FilePanel(FilePanel {
                status: String::new(),
                clipboard: String::new(),
                can_go_up: false,
                ..panel(None, None)
            })),
        ),
        ("browse-panel-long", files(Bottom::FilePanel(long_panel))),
        ("browse-panel-text", files(Bottom::FilePanel(panel(Some(log), Some("Open"))))),
        ("browse-panel-homebrew", files(Bottom::FilePanel(panel(Some(homebrew), Some("To /3ds"))))),
        ("browse-panel-placed", files(Bottom::FilePanel(panel(Some(placed), None)))),
        ("browse-grid", grid("Options", "2 selected", 2, cells(&ACTIONS), 0)),
        ("browse-grid-text", grid("Options", "inspect.log", 2, text_item(("Install", "", false)), 1)),
        ("browse-grid-ds", grid("Options", "Sketch Studio.nds", 2, one_item(false, ("Copy to", "/roms/dsi", true)), 6)),
        ("browse-grid-gba", grid("Options", "Green Gem.gba", 2, one_item(false, ("Copy to", "/gba", true)), 6)),
        ("browse-grid-dump", grid("Options", super::dump::NAME, 2, one_item(true, ("Install", "", false)), 1)),
        ("browse-grid-few", grid("Options", "kgb.cia", 2, cells(&ACTIONS[..5]), 3)),
        ("browse-grid-view", grid("View", "Folders stay first", 1, view(), 1)),
        ("browse-grid-view-switch", grid("View", "Folders stay first", 1, view(), 6)),
        ("browse-grid-four", grid("Order", "", 1, cells(&VIEW), 0)),
        (
            "browse-grid-long",
            grid(
                "A title that is much too long for the header",
                "A note that is far too long as well",
                2,
                long_cells(),
                15,
            ),
        ),
        ("browse-properties", properties(Archive, THEME, "8 of 10", folders)),
        ("browse-properties-many", properties(FileKind::Several, "3 items", "3 selected", many)),
        ("browse-properties-long", properties(Folder, spaced, "214 of 214", wide_facts)),
        ("browse-viewer", picture::viewer("HNI_0007.JPG", true, true, "/DCIM/100NIN03")),
        ("browse-viewer-first", picture::viewer("HNI_0003.JPG", false, true, "/DCIM/100NIN03")),
        (
            "browse-viewer-long",
            picture::viewer(LONG_FILE, false, false, "/roms/Disc Games/Moonlit Keep - Symphony of the Dusk/Disc 1"),
        ),
        ("browse-viewer-small", picture::small_viewer(Scale::Real)),
        ("browse-viewer-filled", picture::small_viewer(Scale::Fill)),
    ]
    .into_iter()
    .chain(parts())
    .chain(ds_and_dumps())
    .chain(prompts())
    .collect()
}

/// DS files going to their folders, one placed, a dump.
fn ds_and_dumps() -> Vec<(&'static str, BottomScreen)> {
    let item = |name: &str, position: &str, facts: Vec<Fact>| {
        info(Other, name, position, "8.0 MB · {2026-11-19}, 16:20", facts)
    };
    let goes = |folder: &str| vec![fact("Goes to", folder, Tone::Plain)];
    let game = item("Dash Karts DS (Europe).nds", "3 of 9", goes("/roms/nds"));
    let dsiware = item("Sketch Studio.nds", "4 of 9", goes("/roms/dsi"));
    let save =
        info(Other, "Dash Karts DS (Europe).sav", "5 of 9", "512.0 KB · {2026-11-19}, 16:21", goes("/roms/nds/saves"));
    let placed = item("Dash Karts DS (Europe).nds", "1 of 4", vec![fact("Type", "DS game", Tone::Plain)]);
    let gba = item("Green Gem.gba", "2 of 6", goes("/gba"));
    let gba_placed = item("Green Gem.gba", "1 of 2", vec![fact("Type", "GBA game", Tone::Plain)]);
    let dump_facts = vec![fact("Type", "Crash dump", Tone::Plain)];
    let dump = info(Other, super::dump::NAME, "3 of 3", "4.0 KB · {2026-11-26}, 21:47", dump_facts);
    let shown = |item: FileInfo, primary: Option<&str>| files(Bottom::FilePanel(panel(Some(item), primary)));
    vec![
        ("browse-panel-ds", shown(game, Some("Install"))),
        ("browse-panel-ds-dsi", shown(dsiware, Some("Install"))),
        ("browse-panel-ds-save", shown(save, Some("Install"))),
        ("browse-panel-ds-placed", shown(placed, None)),
        ("browse-panel-gba", shown(gba, Some("Install"))),
        ("browse-panel-gba-placed", shown(gba_placed, None)),
        ("browse-panel-dump", shown(dump, Some("Open"))),
    ]
}

fn long_cells() -> Vec<Cell> {
    let names = ["Install and then delete everything that was installed afterwards", "x"];
    (0..16)
        .map(|i| Cell {
            label: own(names[i % 2]),
            value: own(if i % 3 == 0 { "A value that is also far too long to fit" } else { "" }),
            is_enabled: i % 5 != 0,
            is_current: false,
            opens_more: i % 2 == 0,
            switch: None,
        })
        .collect()
}

/// The questions Files asks, over its panel.
fn prompts() -> Vec<(&'static str, BottomScreen)> {
    let mut ask_install = prompt(
        "Install 2 packages?",
        "Checkpoint.cia, kgb.cia",
        &[("1 other item skipped: Luma3DS v13.3.zip", Tone::Muted)],
        Vec::new(),
        Some((Key::Y, "Install")),
    );
    ask_install.choices = vec![Choice {
        label: own("Delete the files after install"),
        value: String::new(),
        tone: Tone::Plain,
        is_on: false,
        is_enabled: true,
        key: None,
    }];
    ask_install.alternative = Some(Command::new(Key::Select, own("Select")));
    // An older package than the installed title asks twice.
    let mut ask_older = ask_install.clone();
    ask_older.title = own("Install (with downgrade)?");
    ask_older.title_warning = Some(own("(with downgrade)"));
    ask_older.name = own("kgb.cia");
    ask_older.lines = vec![Line::new(own("Current: 0.25.16, downgrade to 0.8.1"), Tone::Plain)];
    ask_older.confirm = Some(Command::new(Key::Y, own("I understand, install")));
    let counts = super::install_counts::asks(&ask_install);
    let extracting = |name: &str, folder: &str| {
        let tick = |label: &str, value: &str, is_on: bool| Choice {
            label: own(label),
            value: own(value),
            tone: Tone::Plain,
            is_on,
            is_enabled: true,
            key: None,
        };
        Prompt {
            choices: vec![tick("Into a new folder", folder, true), tick("Delete the archive after", "", false)],
            alternative: Some(Command::new(Key::Select, own("Select"))),
            ..prompt(
                "Extract?",
                name,
                &[],
                vec![
                    fact("Contains", "14 files", Tone::Plain),
                    fact("Unpacked", "96.0 MB", Tone::Plain),
                    fact("Free after", "76.3 GB", Tone::Plain),
                ],
                Some((Key::Y, "Extract")),
            )
        }
    };
    let extract = extracting("Themes.7z", "Themes");
    let extract_long = extracting(&heading(THEME), "Sleeping Giants Valley Theme by Example__Maker (10020)");
    let repack = prompt(
        "Archive needs repacking",
        "Game Boy Advance set.7z",
        &[("Repack with a smaller one, or as ZIP", Tone::Plain)],
        vec![fact("Dictionary size", "64 MB", Tone::Bad), fact("Fits here", "16 MB or less", Tone::Plain)],
        None,
    );
    let mut delete = prompt(
        "Delete 2 items?",
        "17694r2.zip, 5985.zip",
        &[("Undo puts them back", Tone::Muted)],
        Vec::new(),
        Some((Key::Y, "Delete")),
    );
    delete.is_dangerous = true;
    delete.cancel.label = own("Keep");
    let mut repack_long = repack.clone();
    repack_long.name = heading(LONG_FILE);
    repack_long.facts[1].value = own("16 MB or less, and a bigger dictionary will not be read");
    repack_long.lines.push(Line::new(own("Or extract it on a computer first"), Tone::Muted));
    let mut delete_many = delete.clone();
    delete_many.name = own("17694r2.zip, 5985.zip, Preview.png, Readme.txt, bgm.bcstm, Cragbeast, Pixel Quest");
    let dump = info(Other, super::dump::NAME, "3 of 3", "4.0 KB · {2026-11-26}, 21:47", Vec::new());
    let not_dump = prompt("Not a crash dump", super::dump::NAME, &[], Vec::new(), None);
    let locked_lines = [("Encrypted archive", Tone::Plain), ("Extract it on a computer", Tone::Muted)];
    let locked = prompt("Cannot extract", "Themes.7z", &locked_lines, Vec::new(), None);
    let mut asks = vec![
        ("browse-ask-not-dump", asking(Bottom::FilePanel(panel(Some(dump), Some("Open"))), not_dump)),
        ("browse-ask-install", asking(package_panel(), ask_install)),
        ("browse-ask-install-older", asking(package_panel(), ask_older)),
        ("browse-ask-extract", asking(archive_panel(), extract)),
        ("browse-ask-extract-long", asking(archive_panel(), extract_long)),
        ("browse-ask-repack", asking(archive_panel(), repack)),
        ("browse-ask-archive-encrypted", asking(archive_panel(), locked)),
        ("browse-ask-repack-long", asking(archive_panel(), repack_long)),
        ("browse-ask-delete", asking(package_panel(), delete)),
        ("browse-ask-delete-many", asking(package_panel(), delete_many)),
    ];
    asks.extend(counts);
    asks
}
