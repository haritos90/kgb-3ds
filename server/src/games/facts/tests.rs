use super::*;
use crate::catalog::{Feature, Genre, Platform};
use crate::games::tests::{card, fixture, on_card, place};
use crate::title_id::{DEMO, GAME};
use crate::{catalog, time};

/// Published rows of real title IDs, under made-up names.
const ROWS: [&str; 19] = [
    "0004000000030600\tgame\t3.5.0\t\t15645\taction|racing\tonline|local|download_play|streetpass|spotpass|nintendo_network|mii\tja\tcard_download\tDash Karts 7\tFernhollow",
    "0004000000030700\tgame\t3.5.0\t\t15617\tparty|racing\tonline|local|download_play|streetpass|spotpass|nintendo_network|mii\ten|fr|de|it|es|nl|pt|ru\tcard_download\tDash Karts 7\tFernhollow",
    "0004000000030800\tgame\t3.5.0\t\t15631\taction|multiplayer|racing|sports\tlocal|download_play|streetpass|spotpass|nintendo_network|mii\ten|fr|es\tcard_download\tDash Karts 7\tFernhollow",
    "0004000000038100\tdemo\t\t\t15694\taction|racing\tmii\ten|fr|es\tcard_download\tSkyglider Demo\tOwlfeather",
    "0004000000040800\tvirtual_console\t\t\t\taction\t\ten\tgame_boy\tJumper Land\tOwlfeather",
    "0004000000047800\tgame\t\t0.0.0\t\tsimulation\tstreetpass\ten\tcard\tRunway Atelier\tBrindle Works",
    "0004000000055D00\tgame\t5.7.0\t\t15990\trpg\tonline|local|streetpass|spotpass|nintendo_network\ten|fr|de|it|es\tcard_download\tMoonlit Saga\tFernhollow",
    "0004000000099900\tvirtual_console\t\t\t15743\taction\t\ten\tnes\tPixel Hopper\tOwlfeather",
    "0004000000099D00\tvirtual_console\t\t\t15792\trpg|simulation|sports\t\ten\tgame_boy_color\tMeadow Ranch Days\tOwlfeather",
    "0004000000123400\tgame\t\t0.1.0\t16399\trpg\tstreetpass\ten\tcard_download\tLantern Quest\tBrindle Works",
    "0004000000126300\tgame\t1.3.0\t\t16479\taction|adventure|fighting\tonline|local|streetpass|nintendo_network|new_3ds\ten|fr|es\tcard_download\tIronclad Duel\tFernhollow",
    "0004000E00020800\taddon\t14.8.0\t0.2.0\t\t\t\t\t\tCourtyard Update\t",
    "0004000E00021800\taddon\t14.6.0\t0.2.0\t\t\t\t\t\tMosaic Update\t",
    "0004000E00022800\taddon\t14.7.0\t0.3.0\t\t\t\t\t\tFerry Update\t",
    "0004000E00027800\taddon\t9.0.0\t0.0.0\t\t\t\t\t\tGarden Update\t",
    "0004000E004C5700\taddon\t6.1.6\t\t\t\t\t\t\tFigurine Welcome Update\t",
    "0004008C00008800\taddon\t\t0.0.0\t\t\t\t\t\tBeacon Content\t",
    "0004008C00191200\taddon\t\t0.0.0\t\t\t\t\t\tHarbor Content\t",
    "000480044B323245\tdsiware\t\t\t15841\taction|racing|sports\t\ten\tdownload\tCoastline Sports\tOwlfeather",
];

const KART_LISTED: u64 = 0x0004_0000_0003_0600;
const PLAZA: u64 = 0x0004_0010_0002_1800;
const UNKNOWN: u64 = 0x0004_0000_0FFF_FF00;

/// The table of `ROWS`, with its header.
fn table() -> String {
    let mut text: Vec<&str> = std::iter::once(fixture::PLAIN_HEADER).chain(ROWS).collect();
    text.push("");
    text.join("\n")
}

/// What a card holding `table` tells of `ids`.
fn of_table(name: &str, table: &str, ids: impl IntoIterator<Item = u64>) -> Facts {
    let (fs, root) = card(name);
    place(&root, table.as_bytes());
    Facts::read(&fs, ids).unwrap()
}

/// Each ID of `rows` under every high half, and unknowns.
fn every_kind<'a>(rows: impl IntoIterator<Item = &'a str>) -> Vec<u64> {
    let highs = [GAME, DEMO, title_id::UPDATE, title_id::DLC, SYSTEM, title_id::DSIWARE];
    let lows = rows.into_iter().filter_map(|row| title_id::parse(row.get(..16)?)).map(title_id::low);
    let lows = lows.chain([0, title_id::low(UNKNOWN)]);
    lows.flat_map(|low| highs.map(|high| title_id::with_high(u64::from(low), high))).collect()
}

#[test]
fn a_listed_game_has_its_versions_store_data_and_day() {
    let facts = of_table("facts-row", &table(), every_kind(ROWS));
    let kart = facts.of(KART_LISTED).unwrap();
    assert_eq!(kart.known.update, Some(3 << 10 | 5 << 4));
    assert_eq!((kart.released, kart.publisher), (time::parse_day("2012-11-01"), "Fernhollow"));
    let europe = facts.of(0x0004_0000_0003_0700).unwrap().store;
    assert_eq!(europe.genres().collect::<Vec<_>>(), [Genre::Party, Genre::Racing]);
    assert!(europe.features().any(|feature| feature == Feature::StreetPass));
    assert_eq!(europe.languages().collect::<Vec<_>>(), ["EN", "FR", "DE", "IT", "ES", "NL", "PT", "RU"]);
    assert_eq!(europe.platform, Some(Platform::CardAndDownload));
    assert_eq!(facts.of(0x0004_0000_0004_7800).unwrap().known, Known { update: None, dlc: Some(0) });
    assert_eq!(facts.of(0x0004_0000_0004_0800).unwrap().store.platform, Some(Platform::GameBoy));
    assert_eq!(facts.of(UNKNOWN), None);
}

#[test]
fn a_row_without_its_base_stands_for_every_kind() {
    let facts = of_table("facts-addon", &table(), every_kind(ROWS));
    let amiibo = facts.of(0x0004_000E_004C_5700).unwrap();
    assert_eq!((amiibo.kind, amiibo.store, amiibo.released), (Listed::Addon, Store::default(), None));
    assert_eq!((facts.of(0x0004_0000_004C_5700), amiibo.publisher), (Some(amiibo), ""));
    assert_eq!(facts.of(PLAZA).unwrap().known.update, Some(14 << 10 | 6 << 4));
    // A demo's ID is not its game's.
    assert_eq!(facts.of(0x0004_0002_0003_0600), None);
}

#[test]
fn only_a_table_that_was_asked_tells_a_class() {
    let facts = of_table("facts-class", &table(), [KART_LISTED, UNKNOWN, PLAZA]);
    let classes = [KART_LISTED, UNKNOWN, PLAZA].map(|id| facts.class(id));
    assert_eq!(classes, [Class::Game, Class::Homebrew, Class::System].map(Some));
    assert_eq!(facts.class(0x0004_0000_0EEE_EE00), None);
    let none = Facts::default();
    assert!(!none.has_table() && none.of(KART_LISTED).is_none() && none.class(KART_LISTED).is_none());
}

#[test]
fn a_system_app_is_listed_unless_the_table_was_asked_and_lacks_it() {
    let stranger = 0x0004_0010_0EEE_EE00;
    let facts = of_table("facts-lists", &table(), [PLAZA, KART_LISTED]);
    assert!(facts.lists(PLAZA) && facts.lists(KART_LISTED));
    assert!(facts.lists(stranger) && Facts::default().lists(stranger), "not asked, or no table");
    assert!(!of_table("facts-stranger", &table(), [stranger]).lists(stranger));
}

#[test]
fn an_unreadable_table_tells_nothing() {
    let facts = of_table("facts-unreadable", "title\tname\nno columns\n", [KART_LISTED]);
    assert!(!facts.has_table() && facts.of(KART_LISTED).is_none() && facts.class(UNKNOWN).is_none());
}

#[test]
fn facts_cover_the_titles_asked_until_the_table_changes() {
    let (fs, root) = card("facts-card");
    let none = Facts::read(&fs, [KART_LISTED]).unwrap();
    assert!(!none.has_table() && none.covers(&fs, [KART_LISTED, UNKNOWN]).unwrap());
    place(&root, table().as_bytes());
    assert!(!none.covers(&fs, [KART_LISTED]).unwrap());
    let read = Facts::read(&fs, [KART_LISTED, PLAZA]).unwrap();
    assert!(read.has_table() && read.covers(&fs, [KART_LISTED, 0x0004_000E_0003_0600]).unwrap());
    assert!(!read.covers(&fs, [UNKNOWN]).unwrap());
    place(&root, format!("{}{}\n", table(), ROWS[0].replace("0600", "0601")).as_bytes());
    assert!(!read.covers(&fs, [KART_LISTED]).unwrap());
    std::fs::remove_file(on_card(&root, GAMES_FILE)).unwrap();
    assert!(!read.covers(&fs, [KART_LISTED]).unwrap());
}

/// Checks `facts` against the compiled catalogue for each of `ids`.
fn check_parity(facts: &Facts, ids: &[u64]) {
    for id in ids.iter().copied() {
        let fact = facts.of(id);
        let name = title_id::hex(id);
        assert_eq!(fact.map(|fact| fact.kind), catalog::listed_as(id), "{name}");
        assert_eq!(fact.map_or_default(|fact| fact.known), catalog::known(id), "{name}");
        assert_eq!(fact.and_then(|fact| fact.released), catalog::released(id), "{name}");
        assert_eq!(fact.map(|fact| fact.store), catalog::store(id), "{name}");
        assert_eq!(facts.class(id), Some(catalog::class(id)), "{name}");
        let is_system_app = title_id::high(id) == SYSTEM && facts.lists(id);
        assert_eq!(is_system_app, catalog::is_system_app(id), "{name}");
    }
}

#[test]
fn a_made_up_table_answers_as_the_compiled_catalogue() {
    let ids = every_kind(ROWS);
    check_parity(&of_table("facts-parity", &table(), ids.iter().copied()), &ids);
}

#[test]
fn every_row_of_the_compiled_catalogue_reads_the_same() {
    let compiled = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/catalog.tsv")).unwrap();
    let rows = || compiled.lines().skip(1);
    let ids = every_kind(rows());
    let maker = |at: usize| format!("Maker {}", at % 700);
    let lines: Vec<String> = rows().enumerate().map(|(at, row)| format!("{row}\t{}\n", maker(at))).collect();
    let table = format!("{}\n{}", fixture::PLAIN_HEADER, lines.concat());
    let facts = of_table("facts-whole", &table, ids.iter().copied());
    check_parity(&facts, &ids);
    let makers = rows().enumerate().map(|(at, row)| (title_id::parse(&row[..16]).unwrap(), maker(at)));
    assert!(makers.into_iter().all(|(id, maker)| facts.of(id).unwrap().publisher == maker));
}

/// What the rows of 300 installed titles take.
const FACTS_FOR_300_MAX_BYTES: usize = 13_600;

#[test]
fn the_rows_of_300_installed_titles_stay_small() {
    let facts = of_table("facts-memory", &fixture::table(), (0..300).map(fixture::id));
    assert_eq!((facts.rows.len(), facts.publishers.len()), (300, 7), "each publisher once");
    assert!(facts.bytes() <= FACTS_FOR_300_MAX_BYTES, "{}", facts.bytes());
}
