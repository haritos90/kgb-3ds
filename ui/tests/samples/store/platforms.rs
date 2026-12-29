//! Multi-platform Store picker, retro shelves, discovery cards, and Details.

use ui::lang::Label;
use ui::model::controls::store::{DOWNLOAD, OPTIONS, PLATFORM, RETRY, SHOTS, VIEW};
use ui::model::{
    Action, Bottom, BottomScreen, Cell, FactGroup, Focus, GameDetail, Grid, Hint, Key, Line, List, Menu, MenuRow,
    Notice, Opens, Pair, Place, Standing, StoreCheck, StoreFilter, StoreItem, StoreList, StorePanel, StoreRow,
    StoreSection, Tab, Tone, Top, TopScreen,
};
use ui::screens::{MENU_WINDOW, store_shelf_chips_rest, store_shelf_pills_rest};

use super::super::lists::lone;
use super::super::title_menus::row as menu_row;
use super::super::title_pages::{group, properties_bottom, properties_top};
use super::super::{dates, fill, hints, language, own, text};
use super::pages::{cell, details_row, fact, list_options};
use super::{at, on_store, summary};

const PRIMARY_LABELS: [(Label, bool); 13] = [
    (Label::Platform3ds, false),
    (Label::StorePlatformDsDsi, false),
    (Label::StorePlatformGba, false),
    (Label::StorePlatformGb, false),
    (Label::StorePlatformGbc, false),
    (Label::SystemNes, false),
    (Label::StorePlatformSnes, false),
    (Label::StorePlatformMd, false),
    (Label::StorePlatformSms, false),
    (Label::StorePlatformGg, false),
    (Label::StorePlatformPce, false),
    (Label::StorePlatformPs1, true),
    (Label::StorePlatformArcade, true),
];

const SECONDARY_LABELS: [(Label, bool); 13] = [
    (Label::SystemVb, false),
    (Label::StorePlatformFds, false),
    (Label::StorePlatformNgp, false),
    (Label::StorePlatformNgpc, false),
    (Label::StorePlatformWs, false),
    (Label::StorePlatformWsc, false),
    (Label::StorePlatformA26, false),
    (Label::StorePlatformA78, false),
    (Label::StorePlatformLynx, false),
    (Label::StorePlatform32x, true),
    (Label::StorePlatformSegacd, false),
    (Label::StorePlatformSg, false),
    (Label::StorePlatformN64, true),
];

fn retro_shelves() -> Vec<String> {
    vec![
        text(Label::ChipAll),
        text(Label::ChipPopular),
        text(Label::ChipTopRated),
        text(Label::ChipAchievements),
        own("Cobalt Gems"),
        text(Label::ChipPlayLater),
    ]
}

fn retro_counts() -> Vec<usize> {
    vec![412, 80, 64, 128, 12, 5]
}

fn retro_rows() -> Vec<StoreRow> {
    let ra = text(Label::StoreRaBadge);
    let pop = |rank: u32| fill(Label::StorePopRank, &[&rank.to_string()]);
    vec![
        StoreRow {
            name: own("Cobalt Drift"),
            standing: Standing::Listed,
            detail: pop(1),
            is_starred: false,
            region: own("USA"),
            platform: ra.clone(),
            ..StoreRow::default()
        },
        StoreRow {
            name: own("Amber Ridge"),
            standing: Standing::Absent,
            detail: own("9.1"),
            is_starred: true,
            region: own("EUR"),
            platform: ra.clone(),
            ..StoreRow::default()
        },
        StoreRow {
            name: own("Lantern Echo"),
            standing: Standing::Absent,
            detail: pop(4),
            is_starred: false,
            region: own("JPN"),
            platform: ra,
            ..StoreRow::default()
        },
        StoreRow {
            name: own("Harbor Compass"),
            standing: Standing::Absent,
            detail: own("8.4"),
            is_starred: true,
            region: own("USA"),
            platform: String::new(),
            ..StoreRow::default()
        },
        StoreRow {
            name: own("Copper Horizon"),
            standing: Standing::Listed,
            detail: pop(9),
            is_starred: false,
            region: own("EUR"),
            platform: String::new(),
            ..StoreRow::default()
        },
        StoreRow {
            name: own("Glass Bastion"),
            standing: Standing::Absent,
            detail: fill(Label::StoreRaCount, &["32"]),
            is_starred: false,
            region: own("USA"),
            platform: String::new(),
            ..StoreRow::default()
        },
    ]
}

fn retro_list(
    title: String,
    shelves: Vec<String>,
    shelf_at: usize,
    counts: Vec<usize>,
    rows: Vec<StoreRow>,
    check: StoreCheck,
) -> TopScreen {
    let total = rows.len();
    let has_table = !rows.is_empty();
    let cursor = has_table.then_some(0);
    let shift = store_shelf_pills_rest(language().locale(), &title, &shelves, shelf_at, &counts, "", 0);
    let hint = |key: Key, label: Label| Hint::new(vec![key], text(label));
    let first = if has_table {
        hint(OPTIONS.key, OPTIONS.label)
    } else {
        match check {
            StoreCheck::NotDownloaded => hint(DOWNLOAD.key, DOWNLOAD.label),
            StoreCheck::Offline | StoreCheck::Failed => hint(RETRY.key, RETRY.label),
            _ => hint(OPTIONS.key, OPTIONS.label),
        }
    };
    let hints = vec![first, hint(PLATFORM.key, PLATFORM.label)];
    let body = StoreList {
        section: StoreSection::Games,
        title,
        summary: summary(Label::ViewKeyPopular, false),
        search: String::new(),
        check,
        is_narrowed: shelf_at > 0,
        has_table,
        filter: StoreFilter::All,
        shelves,
        shelf_at,
        shift,
        focus: Focus::None,
        counts,
        rows: List { rows, cursor, first: 0, total },
    };
    TopScreen { hints, ..lone(Top::Store(body)) }
}

fn retro_panel(
    title: String,
    shelves: Vec<String>,
    shelf_at: usize,
    item: Option<GameDetail>,
    position: &str,
    third: Action,
) -> BottomScreen {
    let shift = store_shelf_chips_rest(&shelves, shelf_at, 0);
    let actions = vec![
        Action { binding: OPTIONS, is_primary: true, is_enabled: true },
        third,
        Action { binding: VIEW, is_primary: false, is_enabled: true },
    ];
    let panel = StorePanel {
        section: StoreSection::Games,
        title,
        item: item.map(StoreItem::Game),
        position: own(position),
        filter: StoreFilter::All,
        shelves,
        shelf_at,
        shift,
        is_searched: false,
        actions,
    };
    on_store(Bottom::StorePanel(Box::new(panel)))
}

fn gba_card(collection: &str) -> GameDetail {
    GameDetail {
        name: own("Cobalt Drift"),
        publisher: own("Harbor Labs"),
        kind: fill(Label::StorePopRank, &["1"]),
        platform: text(Label::PlatformGameBoyAdvance),
        tags: vec![text(Label::StoreRaBadge)],
        region: own("USA"),
        product: fill(Label::StoreRaCount, &["48"]),
        day: own("2004"),
        languages: String::new(),
        standing: Standing::Listed,
        title_id: String::new(),
        added: dates::full("2026-11-24"),
        rating: own("9.1"),
        collection: own(collection),
    }
}

fn ps1_old3ds_card() -> GameDetail {
    GameDetail {
        name: own("Velvet Bastion"),
        publisher: own("Northlight"),
        kind: fill(Label::StorePopRank, &["3"]),
        platform: text(Label::StorePlatformPsxFull),
        tags: vec![text(Label::StoreRaBadge), text(Label::StoreNew3dsHint)],
        region: own("USA"),
        product: fill(Label::StoreRaCount, &["36"]),
        day: own("1998"),
        languages: String::new(),
        standing: Standing::Absent,
        title_id: String::new(),
        added: String::new(),
        rating: own("8.7"),
        collection: String::new(),
    }
}

fn scrolled_menu(title: Label, note: Label, rows: &[MenuRow], cursor: usize) -> BottomScreen {
    let mut place = Place::default();
    place.jump(cursor, rows.len(), MENU_WINDOW);
    let menu = Menu {
        title: text(title),
        note: text(note),
        has_back: true,
        rows: place.list(rows.len(), MENU_WINDOW, |at| rows[at].clone()),
        shift: place.shift(rows.len(), MENU_WINDOW),
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    on_store(Bottom::Menu(menu))
}

fn primary_picker(used: usize, cursor: usize) -> BottomScreen {
    let mut rows: Vec<MenuRow> = PRIMARY_LABELS
        .iter()
        .enumerate()
        .map(|(at, (label, new_only))| MenuRow {
            name: text(*label),
            value: if *new_only { text(Label::StoreNew3dsHint) } else { String::new() },
            note: String::new(),
            tone: Tone::Muted,
            opens: Opens::Value(at == used),
            is_enabled: true,
        })
        .collect();
    rows.push(MenuRow {
        name: text(Label::StoreMoreSystems),
        value: String::new(),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Page,
        is_enabled: true,
    });
    scrolled_menu(Label::ViewPlatform, Label::HeadView, &rows, cursor)
}

fn secondary_picker(used: Option<usize>, cursor: usize) -> BottomScreen {
    let rows: Vec<MenuRow> = SECONDARY_LABELS
        .iter()
        .enumerate()
        .map(|(at, (label, new_only))| MenuRow {
            name: text(*label),
            value: if *new_only { text(Label::StoreNew3dsHint) } else { String::new() },
            note: String::new(),
            tone: Tone::Muted,
            opens: Opens::Value(used == Some(at)),
            is_enabled: true,
        })
        .collect();
    scrolled_menu(Label::StoreMoreSystems, Label::ViewPlatform, &rows, cursor)
}

fn retro_view() -> BottomScreen {
    let sorts = [
        Label::ViewKeyPopular,
        Label::ViewKeyRating,
        Label::ViewKeyAchievements,
        Label::ViewKeyName,
        Label::ViewKeyYear,
    ];
    let mut cells = vec![
        Cell { opens_more: true, ..cell(Label::ViewPlatform, &text(Label::StorePlatformGba)) },
        Cell { opens_more: true, ..cell(Label::ViewShelf, &text(Label::ChipPopular)) },
    ];
    for (at, sort) in sorts.into_iter().enumerate() {
        cells.push(Cell { is_current: at == 0, ..cell(sort, "") });
    }
    cells.push(Cell { is_enabled: false, ..cell(Label::ViewOrder, &text(Label::ViewDescending)) });
    on_store(Bottom::Grid(Grid { title: text(Label::HeadView), note: String::new(), columns: 1, cells, cursor: 0 }))
}

fn retro_details_groups(about_lines: Vec<String>) -> Vec<FactGroup> {
    let game = vec![
        fact(Label::FactPublisher, "Harbor Labs"),
        fact(Label::FactPlatform, &text(Label::PlatformGameBoyAdvance)),
        fact(Label::FactYear, "2004"),
        fact(Label::FactRegion, "USA"),
        fact(Label::FactPopularity, &fill(Label::StorePopRank, &["1"])),
        fact(Label::FactRating, "9.1"),
        fact(Label::FactAchievements, &fill(Label::StoreRaSummary, &["48", "300"])),
        fact(Label::FactPlayers, "400"),
    ];
    let about = FactGroup { lines: about_lines, ..group(Label::GroupAbout, Vec::new()) };
    let collections = vec![
        Pair::new(own("Cobalt Gems"), fill(Label::StoreCollectionRank, &["1", "Essential pick."])),
        Pair::new(own("Late Night GBA"), fill(Label::StoreCollectionPlace, &["2"])),
        Pair::new(own("Harbor Picks"), text(Label::StoreCollectionHm)),
        Pair::new(text(Label::FactNote), fill(Label::StoreCollectionBy, &["Harbor Club"])),
    ];
    let here = vec![
        fact(Label::FactStatus, &text(Standing::Listed.label())),
        fact(Label::FactAdded, &dates::full("2026-11-24")),
    ];
    vec![
        group(Label::GroupGame, game),
        about,
        group(Label::GroupCollections, collections),
        group(Label::GroupHere, here),
    ]
}

fn retro_details(about_lines: Vec<String>, first: usize) -> (TopScreen, BottomScreen) {
    let groups = retro_details_groups(about_lines);
    let bottom = properties_bottom("Cobalt Drift", "Harbor Labs", None, &groups);
    (properties_top(&groups, first), BottomScreen { tab: Tab::Store, ..bottom })
}

fn retro_options() -> BottomScreen {
    let own_rows = vec![
        details_row(),
        menu_row(Label::StoreShots, "", Tone::Plain, true, true),
        menu_row(Label::StoreRemoveLater, "", Tone::Plain, true, true),
        menu_row(Label::StoreRefresh, "", Tone::Plain, true, true),
    ];
    list_options(Tab::Store, own("Cobalt Drift"), own_rows, "")
}

fn game_shots_none() -> TopScreen {
    let lines = vec![Line::new(text(Label::EmptyGameNoShots), Tone::Muted)];
    let notice = Notice { title: text(Label::StoreShots), lines, progress: None, actions: Vec::new(), pressed: None };
    let back = text(Label::HintBack);
    TopScreen { hints: hints(&[(&[Key::B], &back)]), ..lone(Top::Notice(notice)) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let gba = text(Label::StorePlatformGba);
    let shelves = retro_shelves();
    let short_shelves = shelves[..5].to_vec();
    let short_counts = retro_counts()[..5].to_vec();
    let desc = vec![own("Sail across sunlit reefs and quiet islands in a crisp handheld adventure.")];
    vec![
        (
            "store-retro-list",
            retro_list(gba.clone(), short_shelves, 1, short_counts, retro_rows(), StoreCheck::Current),
        ),
        (
            "store-retro-collection",
            retro_list(gba.clone(), shelves.clone(), 4, retro_counts(), retro_rows(), StoreCheck::Current),
        ),
        (
            "store-retro-not-downloaded",
            retro_list(
                gba.clone(),
                vec![text(Label::ChipAll), text(Label::ChipPlayLater)],
                0,
                Vec::new(),
                Vec::new(),
                StoreCheck::NotDownloaded,
            ),
        ),
        (
            "store-retro-offline",
            retro_list(
                gba,
                vec![text(Label::ChipAll), text(Label::ChipPlayLater)],
                0,
                Vec::new(),
                Vec::new(),
                StoreCheck::Offline,
            ),
        ),
        ("store-retro-details-about", retro_details(desc.clone(), 0).0),
        ("store-retro-details-about-end", retro_details(desc, usize::MAX).0),
        ("store-retro-details-no-desc", retro_details(vec![text(Label::EmptyNoDescription)], 8).0),
        ("store-retro-details-desc-offline", retro_details(vec![text(Label::EmptyDescOffline)], 8).0),
        ("store-games-shots-none", game_shots_none()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let gba = text(Label::StorePlatformGba);
    let ps1 = text(Label::StorePlatformPs1);
    let shelves = retro_shelves();
    let short_shelves = shelves[..5].to_vec();
    let shots = Action { binding: SHOTS, is_primary: false, is_enabled: true };
    let download = Action { binding: DOWNLOAD, is_primary: false, is_enabled: true };
    let retry = Action { binding: RETRY, is_primary: false, is_enabled: true };
    let desc = vec![own("Sail across sunlit reefs and quiet islands in a crisp handheld adventure.")];
    vec![
        ("store-platforms-picker", primary_picker(0, 2)),
        ("store-platforms-picker-mid", primary_picker(2, 7)),
        ("store-platforms-picker-end", primary_picker(2, 13)),
        ("store-platforms-more", secondary_picker(None, 0)),
        ("store-platforms-more-end", secondary_picker(Some(12), 12)),
        ("store-retro-view", retro_view()),
        ("store-retro-options", retro_options()),
        ("store-retro-card", retro_panel(gba.clone(), short_shelves, 1, Some(gba_card("")), &at(1, 80), shots.clone())),
        (
            "store-retro-collection-card",
            retro_panel(gba.clone(), shelves, 4, Some(gba_card("Cobalt Gems")), &at(1, 12), shots.clone()),
        ),
        (
            "store-retro-ps1-old3ds-card",
            retro_panel(ps1, retro_shelves(), 0, Some(ps1_old3ds_card()), &at(3, 95), shots),
        ),
        (
            "store-retro-not-downloaded-card",
            retro_panel(gba.clone(), vec![text(Label::ChipAll), text(Label::ChipPlayLater)], 0, None, "", download),
        ),
        (
            "store-retro-offline-card",
            retro_panel(gba, vec![text(Label::ChipAll), text(Label::ChipPlayLater)], 0, None, "", retry),
        ),
        ("store-retro-details-about", retro_details(desc, 0).1),
    ]
}
