use super::*;
use crate::catalog::{Feature, Genre, Platform};
use crate::games::tests::{card, fixture, on_card, place};
use crate::storage::memory_file;
use crate::time;
use crate::title_id::{DEMO, GAME, SYSTEM};
use crate::version::Version;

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

/// What the table of `ROWS` tells of `ids`.
pub fn known(ids: impl IntoIterator<Item = u64>) -> Facts {
    let mut facts = Facts::asking(ids);
    facts.fill(memory_file(table().into_bytes()).as_mut()).unwrap();
    facts
}

/// The table of `ROWS`, with its header.
pub fn table() -> String {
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
    let facts = known(every_kind(ROWS));
    let kart = facts.of(KART_LISTED).unwrap();
    assert_eq!(kart.known.update, Some(3 << 10 | 5 << 4));
    assert_eq!((kart.released, &*kart.publisher), (time::parse_day("2012-11-01"), "Fernhollow"));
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
    let facts = known(every_kind(ROWS));
    let amiibo = facts.of(0x0004_000E_004C_5700).unwrap();
    assert_eq!((amiibo.kind, amiibo.store, amiibo.released), (Listed::Addon, Store::default(), None));
    assert_eq!((facts.of(0x0004_0000_004C_5700).as_ref(), &*amiibo.publisher), (Some(&amiibo), ""));
    assert_eq!(facts.of(PLAZA).unwrap().known.update, Some(14 << 10 | 6 << 4));
    // A demo's ID is not its game's.
    assert_eq!(facts.of(0x0004_0002_0003_0600), None);
}

#[test]
fn only_a_table_that_was_asked_tells_a_class() {
    let facts = known([KART_LISTED, UNKNOWN, PLAZA]);
    let classes = [KART_LISTED, UNKNOWN, PLAZA].map(|id| facts.class(id));
    assert_eq!(classes, [Class::Game, Class::Homebrew, Class::System].map(Some));
    assert_eq!(facts.class(0x0004_0000_0EEE_EE00), None);
    let none = Facts::default();
    assert!(!none.has_table() && none.of(KART_LISTED).is_none() && none.class(KART_LISTED).is_none());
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

#[test]
fn every_row_tells_its_own_cells_and_no_other_title_s() {
    let facts = known(every_kind(ROWS));
    for row in ROWS {
        let cells: Vec<&str> = row.split('\t').collect();
        let (id, name) = (title_id::parse(cells[0]).unwrap(), cells[9]);
        let fact = facts.of(id).unwrap();
        let version = |raw: Option<u16>| raw.map_or_default(|raw| Version::of_title(raw).to_string());
        let days = fact.released.map_or_default(|at| (at / DAY_SECONDS).to_string());
        let keys = |keys: Vec<&str>| keys.join("|");
        let languages = keys(fact.store.languages().collect()).to_lowercase();
        let genres = keys(fact.store.genres().map(Genre::key).collect());
        let told = [
            fact.kind.key(),
            &version(fact.known.update),
            &version(fact.known.dlc),
            &days,
            &genres,
            fact.store.platform.map_or("", Platform::key),
            &fact.publisher,
        ];
        assert_eq!(told, [cells[1], cells[2], cells[3], cells[4], cells[5], cells[8], cells[10]], "{name}");
        assert_eq!(sorted(&languages), sorted(cells[7]), "{name}");
        assert_eq!(fact.store.features().count(), cells[6].split('|').filter(|key| !key.is_empty()).count(), "{name}");
        // Only an add-on's row stands for other kinds.
        let other = title_id::with_high(id, if title_id::high(id) == DEMO { GAME } else { DEMO });
        assert_eq!(facts.of(other), Some(fact).filter(|fact| fact.kind == Listed::Addon), "{name}");
        assert_eq!(facts.class(id), Some(Class::Game), "{name}");
    }
}

/// The keys of `cell` in one order.
fn sorted(cell: &str) -> Vec<&str> {
    let mut keys: Vec<&str> = cell.split('|').collect();
    keys.sort_unstable();
    keys
}

/// What the rows of 300 installed titles take.
const FACTS_FOR_300_MAX_BYTES: usize = 13_600;
/// The same when no two share a publisher.
const EACH_PUBLISHER_MAX_BYTES: usize = 32_000;

#[test]
fn the_rows_of_300_installed_titles_stay_small() {
    let facts = of_table("facts-memory", &fixture::table(), (0..300).map(fixture::id));
    assert_eq!((facts.rows.len(), facts.publishers.len()), (300, 7), "each publisher once");
    assert!(facts.bytes() <= FACTS_FOR_300_MAX_BYTES, "{}", facts.bytes());
    let row =
        |n: usize| format!("{:016X}\tgame\t\t\t\t\t\t\t\tGame {n}\tThe Lantern Company {n:03}, Ltd.\n", fixture::id(n));
    let rows: String = (0..300).map(row).collect();
    let table = format!("{}\n{rows}", fixture::PLAIN_HEADER);
    let facts = of_table("facts-publishers", &table, (0..300).map(fixture::id));
    assert_eq!((facts.rows.len(), facts.publishers.len()), (300, 300));
    assert!(facts.bytes() <= EACH_PUBLISHER_MAX_BYTES, "{}", facts.bytes());
}
