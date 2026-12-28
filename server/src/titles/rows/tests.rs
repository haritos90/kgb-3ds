use super::*;
use crate::config::SortKey;
use crate::firm::{FirmFile, Luma};
use crate::platform::{Media, Stage, Title};
use crate::retroarch::System;
use crate::roms::{Rom, RomKind};
use crate::titles::known_families as families;

const PLAZA: u64 = 0x0004_0010_0002_1800;
const CHECKPOINT: u64 = 0x0004_0000_0BCF_FF00;
const LUMEN: u64 = 0x0004_0000_000F_F3FF;
const KART: u64 = 0x0004_0000_0003_0600;

fn title(id: u64, size: u64, name: &str, version: u16) -> Title {
    Title { id, media: Some(Media::Sd), size, name: name.into(), version, ..Title::default() }
}

fn file(path: &str, title: &str, size: u64, written: u64) -> HomebrewFile {
    HomebrewFile { path: path.into(), title: title.into(), size, written: Some(written), ..HomebrewFile::default() }
}

fn release(name: &str, version: &str, ids: &[u64], files: &[&str]) -> Release {
    Release {
        name: name.into(),
        version: version.into(),
        released: "2026-10-13".into(),
        ids: ids.to_vec(),
        files: files.iter().map(ToString::to_string).collect(),
        ..Release::default()
    }
}

fn sample(order: Order) -> Vec<Row> {
    let titles = [
        title(CHECKPOINT, 30, "Checkpoint", 5 << 10 | 2 << 4),
        title(KART, 900, "Dash Karts 7", 0),
        title(PLAZA, 40, "Neighborhood Plaza", 0),
        title(LUMEN, 20, "Lumen", 16 << 4),
        title(0x0004_0000_0012_6300, 2700, "Quarry Hunters 4 Ultimate", 0),
    ];
    // 2026-02-02 and 2026-11-17.
    let files = vec![
        file("/3ds/Checkpoint/Checkpoint.3dsx", "Checkpoint", 27, 1_769_990_400),
        file("/3ds/ftpd.3dsx", "ftpd", 11, 1_794_873_600),
        file("/3ds/boot.3dsx", "", 5, 1_794_873_600),
    ];
    let releases = [
        release("Checkpoint", "v5.3.0", &[0xB_CFFF], &["%3DSX%/Checkpoint.3dsx"]),
        release("ftpd", "v3.2.1", &[0xB_EEF5], &["%3DSX%/ftpd.3dsx"]),
    ];
    rows(families(titles.to_vec()), files, &[], &[], &releases, order)
}

fn names(rows: &[Row]) -> Vec<String> {
    let name = |row: &Row| match row {
        Row::Section { section, count } => format!("{section:?} {count}"),
        Row::Rom { .. } => format!("{} rom", row.name()),
        Row::Title { .. } => row.name().to_string(),
        Row::File { .. } => format!("{} file", row.name()),
        Row::Firm { .. } => format!("{} firm", row.name()),
    };
    rows.iter().map(name).collect()
}

#[test]
fn sections_come_in_order_with_their_counts() {
    let found = sample(Order::default());
    let expected = [
        "Games 2",
        "Dash Karts 7",
        "Quarry Hunters 4 Ultimate",
        "System 1",
        "Neighborhood Plaza",
        "Homebrew 5",
        "boot.3dsx file",
        "Checkpoint",
        "Checkpoint file",
        "ftpd file",
        "Lumen",
    ];
    assert_eq!(names(&found), expected);
    assert_eq!(totals(&found), (8, 3733));
    let by_size = names(&sample(Order::by(SortKey::Size)));
    assert_eq!(by_size[1..3], ["Quarry Hunters 4 Ultimate", "Dash Karts 7"]);
    assert_eq!(by_size[6..], ["Checkpoint", "Checkpoint file", "Lumen", "ftpd file", "boot.3dsx file"]);
    let alone = rows(Vec::new(), vec![file("/3ds/a.3dsx", "", 1, 0)], &[], &[], &[], Order::default());
    assert_eq!(names(&alone), ["Homebrew 1", "a.3dsx file"]);
    assert!(rows(Vec::new(), Vec::new(), &[], &[], &[], Order::default()).is_empty());
}

#[test]
fn by_name_a_title_still_unnamed_waits_at_its_section_end_once() {
    const SAGA: u64 = 0x0004_0000_0005_5D00;
    let unnamed = |id: u64| Title { stage: Stage::Listed, ..title(id, 10, "", 0) };
    let listed = [unnamed(SAGA), title(KART, 900, "Dash Karts 7", 0), unnamed(0x0004_0000_0003_0700)];
    let shown = |titles: &[Title], order| names(&rows(families(titles.to_vec()), Vec::new(), &[], &[], &[], order));
    let by_name = ["Games 3", "Dash Karts 7", "0004000000030700", "0004000000055D00"];
    assert_eq!(shown(&listed, Order::default()), by_name);
    assert_eq!(shown(&listed, Order::default().reversed())[1..], by_name[1..]);
    assert_eq!(shown(&listed, Order::by(SortKey::Size))[1], "Dash Karts 7");
    let named = [Title { name: "Alpha".into(), stage: Stage::Named, ..listed[0].clone() }, listed[1].clone()];
    assert_eq!(shown(&named, Order::default()), ["Games 2", "Alpha", "Dash Karts 7"]);
    let nameless = Title { stage: Stage::Named, product: String::new(), ..listed[0].clone() };
    assert_eq!(shown(&[nameless.clone(), listed[1].clone()], Order::default())[2], "0004000000055D00");
    let coded = Title { stage: Stage::Detailed, product: "CTR-P-AAAA".into(), ..nameless };
    assert_eq!(shown(&[coded, listed[1].clone()], Order::default())[1], "CTR-P-AAAA");
}

#[test]
fn files_sort_by_their_day_and_undated_rows_go_last() {
    let by_date = names(&sample(Order::by(SortKey::Date)));
    assert_eq!(by_date[6..], ["boot.3dsx file", "ftpd file", "Checkpoint file", "Checkpoint", "Lumen"]);
    let oldest = names(&sample(Order::by(SortKey::Date).reversed()));
    assert_eq!(oldest[6..], ["Checkpoint file", "boot.3dsx file", "ftpd file", "Checkpoint", "Lumen"]);
}

#[test]
fn a_filter_keeps_one_section_and_counts_them_all() {
    let every = sample(Order::default());
    let games = narrowed(&every, Filter::Games, |_| true);
    assert_eq!(games.counts, [8, 2, 0, 0, 0, 1, 5]);
    assert_eq!(names(&games.rows), ["Games 2", "Dash Karts 7", "Quarry Hunters 4 Ultimate"]);
    let all = narrowed(&every, Filter::All, |_| true);
    assert_eq!((names(&all.rows), all.counts), (names(&every), games.counts));
}

/// How many titles each filter shows of `rows`.
fn counts(rows: &[Row]) -> [usize; Filter::ALL.len()] {
    narrowed(rows, Filter::All, |_| true).counts
}

fn news(rows: &[Row], at: usize) -> News {
    match &rows[at] {
        Row::Title { news, .. } | Row::File { news, .. } | Row::Firm { news, .. } => *news,
        Row::Section { .. } | Row::Rom { .. } => News::default(),
    }
}

#[test]
fn homebrew_rows_carry_their_release_and_other_form() {
    let found = sample(Order::default());
    let checkpoint = news(&found, 7);
    assert_eq!((checkpoint.standing, checkpoint.other), (Standing::Outdated, Some(Other::File)));
    assert_eq!(checkpoint.release, Some(0));
    assert_eq!(news(&found, 8).release, Some(0));
    let file = news(&found, 8);
    assert_eq!((file.standing, file.other), (Standing::Outdated, Some(Other::App(5 << 10 | 2 << 4))));
    assert_eq!((news(&found, 9).standing, news(&found, 9).other), (Standing::Current, None));
    assert_eq!((news(&found, 10).standing, news(&found, 6).standing), (Standing::Unknown, Standing::Unknown));
    assert!(news(&found, 1).release.is_none() && news(&found, 4).release.is_none());
    let files = into_files(found);
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["/3ds/boot.3dsx", "/3ds/Checkpoint/Checkpoint.3dsx", "/3ds/ftpd.3dsx"]);
}

#[test]
fn a_fork_at_an_older_version_is_told_as_the_fork_and_outdated() {
    let releases = [release("Lumen", "v1.30", &[0xFF3], &[]), release("Lumen (new fork)", "v2.1", &[0xFF3], &[])];
    let of = |number| {
        let installed = families(vec![title(LUMEN, 1, "Lumen for 3DS", number)]);
        let news = news(&rows(installed, Vec::new(), &[], &[], &releases, Order::default()), 1);
        (news.release, news.standing)
    };
    assert_eq!(of(2 << 10), (Some(1), Standing::Outdated));
    assert_eq!(of(2 << 10 | 1 << 4), (Some(1), Standing::Current));
    assert_eq!(of(1 << 10 | 30 << 4), (Some(0), Standing::Current), "the original's own version");
}

#[test]
fn apps_that_share_an_id_are_told_apart_by_the_installed_name() {
    let releases = [release("Lumen", "v1.0.0", &[0xFF3], &[]), release("Lumen Two", "v3.0.0", &[0xFF3], &[])];
    let of = |name| {
        let installed = families(vec![title(LUMEN, 1, name, 1 << 10)]);
        let news = news(&rows(installed, Vec::new(), &[], &[], &releases, Order::default()), 1);
        (news.release, news.standing)
    };
    assert_eq!(of("Lumen: Two"), (Some(1), Standing::Outdated));
    assert_eq!([of("Lumen"), of("Another"), of("")], [(Some(0), Standing::Current); 3], "else the first row");
}

#[test]
fn an_installed_dsiware_title_finds_its_release_by_full_id() {
    const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
    let nand = Title { media: Some(Media::Nand), ..title(TWILIGHT, 12, "TWiLight Menu++", 7) };
    let releases = [release("TWiLight Menu++", "v27.25.1", &[TWILIGHT], &[])];
    let found = rows(families(vec![nand]), Vec::new(), &[], &[], &releases, Order::default());
    assert_eq!(names(&found), ["Homebrew 1", "TWiLight Menu++"]);
    assert_eq!((news(&found, 1).release, news(&found, 1).standing), (Some(0), Standing::Unknown));
}

#[test]
fn firms_join_the_homebrew_section() {
    let path = "/luma/payloads/GodMode9.firm";
    let godmode = FirmFile {
        path: path.into(),
        title: "GodMode9".into(),
        version: "v2.2.3".into(),
        size: 9,
        ..FirmFile::default()
    };
    let firms =
        [Firm::Luma(Luma { name: "Luma3DS".into(), ..Luma::decode(13 << 24 | 4 << 16, None) }), Firm::File(godmode)];
    let releases = [
        release("Luma3DS", "v13.5", &[], &["/boot.firm"]),
        release("GodMode9", "v2.2.3", &[], &["%FIRM%/GodMode9.firm"]),
    ];
    let found = rows(Vec::new(), Vec::new(), &firms, &[], &releases, Order::default());
    assert_eq!(names(&found), ["Homebrew 2", "GodMode9 firm", "Luma3DS firm"]);
    assert_eq!((news(&found, 1).standing, news(&found, 2).standing), (Standing::Current, Standing::Outdated));
    assert_eq!((news(&found, 1).release, news(&found, 2).release), (Some(1), Some(0)));
    assert_eq!((found[1].id(), found[2].id()), (Some(RowId::Firm(path.into())), Some(RowId::Luma)));
    assert!(found[2].is(&RowId::Luma) && !found[1].is(&RowId::Luma) && found[1].is(&RowId::Firm(path.into())));
    assert_eq!((counts(&found), totals(&found)), ([2, 0, 0, 0, 0, 0, 2], (2, 9)));
    assert_eq!(outdated(&found), 1);
    assert!(into_files(found).is_empty());
}

#[test]
fn the_cursor_never_rests_on_a_section() {
    let found = sample(Order::default());
    assert_eq!(settle(&found, 0), 1);
    assert_eq!(settle(&found, 3), 4);
    assert_eq!(step(&found, 2, 1), 4);
    assert_eq!(step(&found, 4, -1), 2);
    assert_eq!(step(&found, 1, -1), 10);
    assert_eq!(step(&found, 10, 1), 1);
    assert_eq!(step(&found, 0, 0), 1);
    assert_eq!(step(&found, 1, 3), 6);
    assert_eq!(page(&found, 1, 1, 4), 6);
    assert_eq!(page(&found, 1, 2, 8), 10);
    assert_eq!(page(&found, 7, -1, 8), 1);
    assert_eq!(page(&found, 6, -1, 3), 4);
    assert_eq!(step(&[], 0, 1), 0);
    assert_eq!(page(&[], 0, 1, 8), 0);
}

#[test]
fn a_place_counts_within_its_section() {
    let found = sample(Order::default());
    assert_eq!(place(&found, 4), Some((1, 1)));
    assert_eq!(place(&found, 8), Some((3, 5)));
    assert_eq!(place(&found, 5), None);
    assert_eq!(place(&found, 99), None);
    assert_eq!(found[8].id(), Some(RowId::File("/3ds/Checkpoint/Checkpoint.3dsx".into())));
    assert_eq!((found[0].id(), found[1].id()), (None, Some(RowId::Family(KART))));
    assert!(found[1].is(&RowId::Family(KART)) && !found[2].is(&RowId::Family(KART)));
    assert!(found[8].is(&RowId::File("/3ds/Checkpoint/Checkpoint.3dsx".into())));
}

fn rom(path: &str, kind: RomKind, title: &str, size: u64) -> Arc<Rom> {
    Arc::new(Rom { kind, path: path.into(), title: title.into(), size, ..Rom::default() })
}

#[test]
fn ds_gba_and_older_games_have_sections_of_their_own() {
    const SPORTS: u64 = 0x0004_8004_4B32_3245;
    let titles = vec![
        title(KART, 900, "Dash Karts 7", 0),
        Title { media: Some(Media::Nand), ..title(SPORTS, 30, "Coastal Super Sports", 0) },
        title(CHECKPOINT, 30, "Checkpoint", 0),
    ];
    let roms = [
        rom("/roms/nds/Dash Karts DS.nds", RomKind::Ds, "DASHKARTS DS", 64),
        rom("/gba/Emerald.gba", RomKind::Gba, "GREEN GEM 01", 16),
        rom("/roms/dsi/Ware.nds", RomKind::Ds, "WARE", 8),
        rom("/roms/nes/Star Quest.nes", RomKind::Retro(System::Nes), "", 1),
    ];
    let found = rows(families(titles), Vec::new(), &[], &roms, &[], Order::default());
    let expected = [
        "Games 1",
        "Dash Karts 7",
        "DsGames 3",
        "Coastal Super Sports",
        "DASHKARTS DS rom",
        "WARE rom",
        "GbaGames 1",
        "Emerald rom",
        "RetroGames 1",
        "Star Quest rom",
        "Homebrew 1",
        "Checkpoint",
    ];
    assert_eq!(names(&found), expected);
    assert_eq!(counts(&found), [7, 1, 3, 1, 1, 0, 1]);
    assert_eq!(found[7].id(), Some(RowId::Rom("/gba/Emerald.gba".into())));
    assert!(found[7].is(&RowId::Rom("/gba/Emerald.gba".into())) && !found[4].is(&RowId::Rom("/x".into())));
    let of = |filter| names(&narrowed(&found, filter, |_| true).rows);
    assert_eq!(of(Filter::GbaGames), ["GbaGames 1", "Emerald rom"]);
    assert_eq!(of(Filter::RetroGames), ["RetroGames 1", "Star Quest rom"]);
    let by_size = rows(Vec::new(), Vec::new(), &[], &roms, &[], Order::by(SortKey::Size));
    assert_eq!(names(&by_size)[1..3], ["DASHKARTS DS rom", "WARE rom"]);
}

#[test]
fn paired_home_icons_fold_their_backing_rom_and_keep_every_icon_and_lone_rom() {
    use crate::platform::{CoreInfo, CoreMode, Probed, Runner};
    let starter = |id: u64, name: &str, probed: Probed| Title {
        product: "CTR-H-TEST01".into(),
        starts: Some(forwarder::probed(probed)),
        ..title(id, 1, name, 0)
    };
    let own = |key: &str| Runner::Core(CoreInfo { key: key.into(), version: Some(1), mode: CoreMode::Own });
    let mut broken = starter(0x0004_0000_0FF4_0200, "Puzzle Town", Probed::card("/roms/nds/Puzzle Town.nds".into()));
    broken.starts =
        Some(Arc::new(Starts { path: "/roms/nds/Puzzle Town.nds".into(), is_there: Some(false), ..Starts::default() }));
    let titles = vec![
        // Two DS icons start the same ROM across cases.
        starter(0x0004_0000_0FF4_0100, "Star Racer", Probed::card("/ROMS/nds/star racer.nds".into())),
        Title {
            media: Some(Media::Nand),
            ..starter(0x0004_8004_4B5A_5A41, "Star Racer DSi", Probed::card("/roms/nds/Star Racer.nds".into()))
        },
        broken,
        // Two retro icons start the same GB Color ROM.
        starter(
            0x0004_0000_0931_0100,
            "Pocket Lantern Blue",
            Probed { path: "/ROMS/GB/pocket lantern.gbc".into(), runner: own("gambatte") },
        ),
        starter(
            0x0004_0000_0931_0101,
            "Pocket Lantern Grey",
            Probed { path: "/roms/gb/Pocket Lantern.gbc".into(), runner: own("gambatte") },
        ),
        // A bundled Red Viper icon folds no SD ROM.
        starter(0x0004_0000_0931_0200, "Star Volley Icon", Probed { path: String::new(), runner: Runner::RedViper }),
    ];
    let roms = [
        rom("/roms/nds/Star Racer.nds", RomKind::Ds, "STARRACER", 64),
        rom("/gba/Gem.gba", RomKind::Gba, "GEM", 8),
        rom("/roms/gb/Pocket Lantern.gbc", RomKind::Retro(System::Gbc), "", 4),
        rom("/roms/nes/Star Quest.nes", RomKind::Retro(System::Nes), "", 2),
        rom("/roms/vb/Star Volley.vb", RomKind::Retro(System::Vb), "", 3),
    ];
    let found = rows(families(titles), Vec::new(), &[], &roms, &[], Order::default());
    let expected = [
        "DsGames 3",
        "Puzzle Town",
        "Star Racer",
        "Star Racer DSi",
        "GbaGames 1",
        "Gem rom",
        "RetroGames 5",
        "Pocket Lantern Blue",
        "Pocket Lantern Grey",
        "Star Quest rom",
        "Star Volley rom",
        "Star Volley Icon",
    ];
    assert_eq!(names(&found), expected);
    assert_eq!(counts(&found), [9, 0, 3, 1, 5, 0, 0]);
    let has_rom = |at: &str| found.iter().any(|row| matches!(row, Row::Rom { rom, .. } if rom.path == at));
    assert!(!has_rom("/roms/nds/Star Racer.nds") && !has_rom("/roms/gb/Pocket Lantern.gbc"));
    assert!(has_rom("/gba/Gem.gba") && has_rom("/roms/nes/Star Quest.nes") && has_rom("/roms/vb/Star Volley.vb"));
}

#[test]
fn filters_name_their_section() {
    let sections =
        [Section::Games, Section::DsGames, Section::GbaGames, Section::RetroGames, Section::System, Section::Homebrew];
    assert_eq!(Filter::ALL.map(Filter::section)[1..], sections.map(Some));
    assert_eq!(Filter::All.section(), None);
}

#[test]
fn a_search_keeps_the_rows_it_accepts_in_sections_counted_again() {
    let every = sample(Order::default());
    let holds = |row: &Row| row.name().to_lowercase().contains('k');
    let kept = narrowed(&every, Filter::All, holds);
    assert_eq!(names(&kept.rows), ["Games 1", "Dash Karts 7", "Homebrew 2", "Checkpoint", "Checkpoint file"]);
    assert_eq!(kept.counts, [3, 1, 0, 0, 0, 0, 2], "chips count what the search keeps");
    assert_eq!(kept.places, [0, 1, 5, 7, 8], "where each stands in the whole list");
    let homebrew = narrowed(&every, Filter::Homebrew, holds);
    assert_eq!((names(&homebrew.rows)[0].as_str(), homebrew.places.as_slice()), ("Homebrew 2", [5, 7, 8].as_slice()));
    assert_eq!(homebrew.counts, kept.counts, "a filter counts for no other");
}

#[test]
fn a_search_that_finds_nothing_leaves_no_section() {
    let kept = narrowed(&sample(Order::default()), Filter::All, |_| false);
    assert!(kept.rows.is_empty() && kept.places.is_empty());
}

#[test]
fn ctr_h_forwarders_and_icons_land_in_their_target_game_section() {
    use crate::platform::{CoreInfo, CoreMode, Probed, Runner};
    let icon = |id: u64, name: &str, product: &str, probed: Probed| Title {
        product: product.into(),
        starts: Some(forwarder::probed(probed)),
        ..title(id, 4 << 20, name, 1)
    };
    let own = |key: &str| Runner::Core(CoreInfo { key: key.into(), version: Some(1), mode: CoreMode::Own });
    let titles = vec![
        icon(
            0x0004_0000_0931_0100,
            "Pocket Lantern",
            "CTR-H-GB9AC3",
            Probed { path: "/roms/gb/Pocket Lantern.gbc".into(), runner: own("gambatte") },
        ),
        icon(
            0x0004_0000_0931_0200,
            "Star Volley",
            "CTR-P-CTAP",
            Probed { path: String::new(), runner: Runner::RedViper },
        ),
        icon(0x0004_0000_0931_0300, "Green Gem", "CTR-H-GBA001", Probed::card("/gba/Green Gem.gba".into())),
        icon(0x0004_0000_0931_0400, "Star Racer", "CTR-H-NDS001", Probed::card("/roms/nds/Star Racer.nds".into())),
    ];
    let found = rows(families(titles), Vec::new(), &[], &[], &[], Order::default());
    let expected =
        ["DsGames 1", "Star Racer", "GbaGames 1", "Green Gem", "RetroGames 2", "Pocket Lantern", "Star Volley"];
    assert_eq!(names(&found), expected);
    assert_eq!(counts(&found), [4, 0, 1, 1, 2, 0, 0]);
}
