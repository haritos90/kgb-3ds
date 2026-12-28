//! Every top and bottom screen the preview renders, in order.

use server::time::DateFormat;
use ui::model::controls::screenshot;
use ui::model::{BottomScreen, Flowing, Top, TopScreen};

use super::{
    browse, browse_bottom, clocks, convert, dates, debug, diag, ds_launch, dump, editor, firms, font_test, forwarders,
    game_card, game_patching, held, home, job_options, launch_as, lists, log, long_names, motion, music, nand, notes,
    notice, pager, paste, picking, picture, qr, reader, refusals, restart, retro_games, roms, save_storage, scan,
    search, settings, settings_top, setup, status_marks, store, sweep, system, system_bottom, system_old_top,
    system_top, tickets, title_describe, title_game_file, title_menus, title_more, title_pages, title_reading,
    title_remove, title_saves, title_table, titles, top, undo, updates, with_status,
};

type TopGroup = fn() -> Vec<(&'static str, TopScreen)>;
type BottomGroup = fn() -> Vec<(&'static str, BottomScreen)>;

/// Samples as a New 3DS draws them, with ZL ZR.
const SHOOTING: [(&str, &str); 5] = [
    ("home", "home-shot"),
    ("browse", "browse-shot"),
    ("titles-list", "titles-list-shot"),
    ("nand-enable", "nand-enable-shot"),
    ("qr", "qr-shot"),
];

/// Samples while jobs run: arrows starting, or half way.
const FLOWING: [(&str, &str, u32); 4] = [
    ("home-installing", "home-flow-rest", 8),
    ("home-installing", "home-flow-half", 12),
    ("titles-panel", "titles-flow-half", 12),
    ("store-panel", "store-flow-half", 12),
];

/// Top screens built by sub-modules.
const TOP_GROUPS: &[TopGroup] = &[
    home::tops,
    browse::tops,
    search::tops,
    convert::tops,
    pager::tops,
    dump::tops,
    lists::tops,
    job_options::tops,
    titles::tops,
    roms::tops,
    title_menus::tops,
    launch_as::tops,
    title_game_file::tops,
    title_more::tops,
    ds_launch::tops,
    retro_games::tops,
    title_describe::tops,
    title_remove::tops,
    title_pages::tops,
    firms::tops,
    game_patching::tops,
    title_saves::tops,
    tickets::tops,
    restart::tops,
    title_reading::tops,
    undo::tops,
    updates::tops,
    nand::tops,
    game_card::tops,
    save_storage::tops,
    game_card::card_refusal_tops,
    notes::tops,
    picture::tops,
    qr::tops,
    font_test::tops,
    diag::battery_tops,
    debug::tops,
    scan::tops,
    editor::tops,
    long_names::tops,
    sweep::tops,
    music::tops,
    status_marks::tops,
    store::tops,
    settings::tops,
    system::tops,
    clocks::tops,
    setup::tops,
];

/// Bottom screens built by sub-modules.
const BOTTOM_GROUPS: &[BottomGroup] = &[
    home::bottoms,
    browse_bottom::bottoms,
    search::bottoms,
    notice::long_prompts,
    convert::bottoms,
    pager::bottoms,
    dump::bottoms,
    lists::bottoms,
    job_options::bottoms,
    restart::bottoms,
    titles::bottoms,
    roms::bottoms,
    forwarders::bottoms,
    title_menus::bottoms,
    launch_as::bottoms,
    title_game_file::bottoms,
    title_more::bottoms,
    ds_launch::bottoms,
    retro_games::bottoms,
    title_describe::bottoms,
    title_remove::bottoms,
    title_pages::bottoms,
    title_saves::bottoms,
    firms::bottoms,
    game_patching::bottoms,
    tickets::bottoms,
    title_reading::bottoms,
    title_table::bottoms,
    nand::bottoms,
    game_card::bottoms,
    save_storage::bottoms,
    game_card::card_refusal_bottoms,
    settings::bottoms,
    system::bottoms,
    status_marks::bottoms,
    store::bottoms,
    clocks::bottoms,
    debug::bottoms,
    motion::bottoms,
    font_test::bottoms,
    notes::bottoms,
    setup::bottoms,
    diag::battery_bottoms,
    undo::bottoms,
    updates::bottoms,
    refusals::bottoms,
    paste::bottoms,
    long_names::bottoms,
    picture::bottoms,
    qr::bottoms,
    scan::bottoms,
    editor::bottoms,
    sweep::bottoms,
    music::bottoms,
];

/// Every top screen the preview renders, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let all = vec![
        ("log-types", log::top_screen(log::TYPES, 0, log::TYPES.len())),
        ("log-refused", log::top_screen(log::REFUSED, 0, log::REFUSED.len())),
        ("log-songs-failed", log::songs_top()),
        ("system", system_top()),
        ("system-old", system_old_top()),
        ("settings-date", settings_top()),
        ("settings-date-list", picking(settings_top())),
        ("log", log::top_screen(log::LOG, 242, 256)),
        ("log-empty", log::top_screen(&[], 0, 0)),
        ("log-scrolled", log::scrolled_top(log::lines(log::LOG).into_iter().cycle().take(15).collect(), 120, 256, 6)),
        ("diag", diag::diag_top()),
        ("diag-storage", diag::storage_top(diag::STORAGE)),
        ("diag-storage-wide", diag::storage_top(diag::STORAGE_WIDE)),
        ("monitor", diag::monitor_new_top()),
        ("monitor-old", diag::monitor_top()),
        ("update-receiving", notice::top(notice::receiving())),
        ("update-finishing", notice::top(notice::finishing())),
        ("update-cancel-ask", notice::update_cancel_top()),
        ("update-restarting", notice::top(notice::restarting())),
        ("browse-reading", notice::reading_top()),
        ("browse-deleting", notice::deleting_top()),
        ("browse-stopping", notice::stopping_top()),
        ("browse-ask-cancel-delete", notice::delete_cancel_top()),
        ("when-done-countdown", notice::countdown_top()),
        ("pad", TopScreen { has_tabs: false, ..top(Top::Pad(diag::pad()), &[]) }),
        (
            "status-longest",
            with_status(
                (&dates::full_in("2026-05-31", DateFormat::MonthNameDayYear), "12:59:59 PM"),
                Some(100),
                false,
                true,
            ),
        ),
        (
            "status-nand",
            with_status(
                (&dates::full_in(dates::TODAY, DateFormat::DayMonthYearDotted), "15:07:34"),
                Some(82),
                false,
                true,
            ),
        ),
        (
            "status-low",
            with_status((&dates::full_in(dates::TODAY, DateFormat::YearMonthDay), "3:07 PM"), Some(12), false, false),
        ),
        (
            "status-charging",
            with_status((&dates::full_in(dates::TODAY, DateFormat::MonthDayYear), "15:07"), Some(64), true, false),
        ),
    ];
    let reader = reader::pages().into_iter().map(|(name, (top, _))| (name, top));
    let tops: Vec<(&str, TopScreen)> =
        all.into_iter().chain(TOP_GROUPS.iter().flat_map(|build| build())).chain(reader).collect();
    let shooting = SHOOTING.iter().filter_map(|(name, shot)| {
        let (_, screen) = tops.iter().find(|(found, _)| found == name)?;
        Some((*shot, TopScreen { screenshot: Some(screenshot::X_Y), ..screen.clone() }))
    });
    let shooting: Vec<(&str, TopScreen)> = shooting.collect();
    held::tops(tops.into_iter().chain(shooting).collect())
}

/// Every bottom screen the preview renders, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let all: Vec<(&str, BottomScreen)> = vec![
        ("system", system_bottom()),
        ("settings-date", settings::page(settings::DATE, settings::top_at(settings::DATE, 5))),
        ("settings-date-list", settings::date_list()),
        ("log", log::bottom_screen(242, 14, 256, "log-20261125-140211.txt")),
        ("log-empty", log::bottom_screen(0, 0, 0, "--")),
        ("log-scrolled", log::scrolled_bottom(120, 14, 256, 6, "--")),
        ("diag", diag::diag_bottom()),
        ("pad", motion::on_pad(diag::pad())),
        ("update-receiving", notice::home_bottom(notice::receiving())),
        ("update-finishing", notice::home_bottom(notice::finishing())),
        ("update-restarting", notice::home_bottom(notice::restarting())),
        ("browse-reading", notice::reading_bottom()),
        ("browse-deleting", notice::deleting_bottom()),
        ("browse-stopping", notice::stopping_bottom()),
        ("browse-ask-cancel-delete", notice::delete_cancel_bottom()),
        ("update-cancel-ask", notice::update_cancel_bottom()),
        ("when-done-countdown", notice::countdown_bottom()),
        ("monitor", diag::monitor_bottom()),
        ("monitor-end", diag::monitor_bottom_end()),
        ("monitor-old-end", diag::monitor_old_bottom_end()),
    ];
    let reader = reader::pages().into_iter().map(|(name, (_, bottom))| (name, bottom));
    let bottoms: Vec<(&str, BottomScreen)> =
        all.into_iter().chain(BOTTOM_GROUPS.iter().flat_map(|build| build())).chain(reader).collect();
    let flowing = FLOWING.iter().filter_map(|(name, flow, steps)| {
        let (_, screen) = bottoms.iter().find(|(found, _)| found == name)?;
        Some((*flow, BottomScreen { flow: Some(Flowing::jobs(*steps)), ..screen.clone() }))
    });
    let flowing: Vec<(&str, BottomScreen)> = flowing.collect();
    held::bottoms(bottoms.into_iter().chain(flowing).collect())
}
