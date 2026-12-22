use super::{known_families as families, *};
use crate::config::Order;
use crate::platform::Items;

const HUNTERS: u64 = 0x0004_0000_0012_6300;

fn title(id: u64, size: u64, name: &str) -> Title {
    Title { id, media: Some(Media::Sd), size, name: name.into(), ..Title::default() }
}

/// The families of `titles` as installed, whatever the table knows.
fn installed(titles: &[Title]) -> Vec<Family> {
    let mut found = families(titles.to_vec());
    found.iter_mut().for_each(|family| family.known = Known::default());
    found
}

fn dlc(low: u64, installed: u32, total: u32) -> Title {
    let items = Some(Items { installed, total: Some(total) });
    Title { items, ..title(0x0004_008C_0000_0000 | low, 7, "") }
}

const PLAZA: u64 = 0x0004_0010_0002_1800;

#[test]
fn kinds_and_family_ids_follow_the_high_half() {
    assert_eq!(Kind::of(HUNTERS), Kind::Game);
    assert_eq!(Kind::of(0x0004_0002_0012_6300), Kind::Game);
    assert_eq!(Kind::of(0x0004_000E_0012_6300), Kind::Update);
    assert_eq!(Kind::of(0x0004_008C_0012_6300), Kind::Dlc);
    assert_eq!(Kind::of(0x0004_8004_484E_4741), Kind::DsiWare);
    assert_eq!(Kind::of(0x0004_0010_0002_1000), Kind::Other);
    let none = HashSet::new();
    assert_eq!(family_id(0x0004_000E_0012_6300, &none), HUNTERS);
    assert_eq!(family_id(0x0004_008C_0012_6300, &none), HUNTERS);
    assert_eq!(family_id(0x0004_0002_0012_6300, &none), 0x0004_0002_0012_6300);
    assert_eq!(family_id(0x0004_8004_484E_4741, &none), 0x0004_8004_484E_4741);
    let listed = HashSet::from([PLAZA]);
    assert_eq!(family_id(0x0004_000E_0002_1800, &listed), PLAZA);
    assert_eq!(family_id(0x0004_008C_0002_1800, &listed), PLAZA);
    assert_eq!(family_id(0x0004_000E_0002_1800, &none), 0x0004_0000_0002_1800);
}

#[test]
fn a_system_app_gathers_its_update_and_is_never_offered() {
    let base = Title { media: Some(Media::Nand), ..title(PLAZA, 9, "") };
    let found = installed(&[title(0x0004_000E_0002_1800, 70, "Plaza update"), base]);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].id, found[0].class), (PLAZA, Class::System));
    assert_eq!(found[0].parts()[..2], [Part::Whole, Part::Whole]);
    assert_eq!(found[0].picks(None), [Pick { slot: Slot::Update, is_on: true }]);
    let alone = families(vec![Title { media: Some(Media::Sd), ..title(PLAZA, 9, "") }]);
    assert!(alone[0].picks(None).is_empty());
}

#[test]
fn an_update_without_its_base_stays_with_its_game() {
    const AMIIBO: u64 = 0x0004_000E_004C_5700;
    let found = families(vec![title(AMIIBO, 5, "Welcome amiibo")]);
    assert_eq!((found[0].id, found[0].class), (0x0004_0000_004C_5700, Class::Game));
    assert_eq!(found[0].parts()[0], Part::Missing);
    let dlc = [title(0x0004_008C_0002_1800, 5, ""), title(0x0004_000E_0002_1800, 5, "")];
    assert_eq!(families(dlc.to_vec())[0].id, 0x0004_0000_0002_1800);
}

#[test]
fn families_have_a_class() {
    let class = |id| families(vec![title(id, 1, "x")])[0].class;
    assert_eq!(class(0x0004_0000_0003_0600), Class::Game);
    assert_eq!(class(0x0004_0000_0FFF_FF00), Class::Homebrew);
    assert_eq!(class(0x0004_000E_0FFF_FF00), Class::Game);
    assert_eq!(class(0x0004_8004_0FFF_FF00), Class::Homebrew);
    assert_eq!(class(0x0004_000E_004C_5700), Class::Game);
    assert_eq!(class(PLAZA), Class::System);
}

#[test]
fn a_game_gathers_its_update_and_dlc() {
    let titles = [
        title(0x0004_000E_0012_6300, 50, "Hunters update"),
        title(0x0004_8004_484E_4741, 3, "Sketch"),
        title(HUNTERS, 2700, "Quarry Hunters 4 Ultimate"),
        dlc(0x0012_6300, 12, 14),
    ];
    let found = installed(&titles);
    assert_eq!(found.len(), 2);
    let game = &found[0];
    assert_eq!((game.id, game.name.as_str(), game.size()), (HUNTERS, "Quarry Hunters 4 Ultimate", 2757));
    assert_eq!(game.parts(), [Part::Whole, Part::Whole, Part::Partial]);
    assert_eq!(game.lead().map(|title| title.id), Some(HUNTERS));
    let alone = &found[1];
    assert_eq!((alone.kind(), alone.parts()), (Kind::DsiWare, [Part::Whole, Part::Absent, Part::Absent]));
}

#[test]
fn a_family_without_its_game_says_so() {
    let found = installed(&[dlc(0x0005_5D00, 3, 3), title(0x0004_000E_0005_5D00, 40, "")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].parts(), [Part::Missing, Part::Whole, Part::Whole]);
    assert_eq!(found[0].lead().map(|title| Kind::of(title.id)), Some(Kind::Update));
    assert_eq!(found[0].name, "0004000E00055D00");
    let unknown = Title { items: None, ..dlc(0x0005_5D00, 0, 0) };
    assert_eq!(installed(&[unknown])[0].parts(), [Part::Missing, Part::Absent, Part::Whole]);
    let untold = Title { items: Some(Items { installed: 2, total: None }), ..dlc(0x0005_5D00, 0, 0) };
    assert_eq!(installed(&[untold])[0].parts()[2], Part::Whole);
}

fn update(version: u16) -> Title {
    Title { version, ..title(0x0004_000E_0012_6300, 50, "") }
}

#[test]
fn a_family_was_installed_when_its_newest_part_was() {
    let game = Title { installed: Some(100), ..title(HUNTERS, 1, "HUNTERS") };
    let found = families(vec![game.clone(), Title { installed: Some(250), ..update(0x0410) }]);
    assert_eq!(found[0].installed, Some(250));
    assert_eq!(families(vec![Title { installed: None, ..game }])[0].installed, None);
}

#[test]
fn known_updates_and_dlc_show_as_missing_or_old() {
    let mut family = installed(&[title(HUNTERS, 1, "HUNTERS")]).remove(0);
    assert_eq!(family.parts(), [Part::Whole, Part::Absent, Part::Absent]);
    family.known = Known { update: Some(0x0420), dlc: Some(0) };
    assert_eq!(family.parts(), [Part::Whole, Part::Missing, Part::Missing]);
    for (has, expected) in [(0x0410, Part::Partial), (0x0420, Part::Whole), (0x0430, Part::Whole)] {
        family.update = Some(update(has));
        assert_eq!(family.parts()[1], expected);
    }
    family.dlc = Some(dlc(0x0012_6300, 3, 3));
    assert_eq!(family.parts()[2], Part::Whole);
    family.known = Known::default();
    family.update = None;
    assert_eq!(family.parts(), [Part::Whole, Part::Absent, Part::Whole]);
}

#[test]
fn an_older_dlc_is_incomplete() {
    let versioned = |version, items| Title { version, ..dlc(0x0012_6300, items, items) };
    let mut family = installed(&[title(HUNTERS, 1, "HUNTERS")]).remove(0);
    family.dlc = Some(versioned(0, 12));
    family.known.dlc = Some(0);
    assert_eq!(family.parts()[2], Part::Whole);
    family.known.dlc = Some(16);
    assert_eq!(family.parts()[2], Part::Partial);
    family.dlc = Some(versioned(32, 12));
    assert_eq!(family.parts()[2], Part::Whole);
    family.dlc = Some(Title { items: None, ..versioned(0, 0) });
    assert_eq!(family.parts()[2], Part::Partial);
}

#[test]
fn a_missing_update_is_not_offered_for_removal() {
    let mut family = installed(&[title(HUNTERS, 1, "HUNTERS"), dlc(0x0012_6300, 1, 1)]).remove(0);
    family.known = Known { update: Some(0x0420), dlc: Some(0) };
    let on = |slot, is_on| Pick { slot, is_on };
    assert_eq!(family.parts()[1], Part::Missing);
    assert_eq!(family.picks(None), [on(Slot::Game, true), on(Slot::Dlc, false)]);
}

#[test]
fn families_take_what_the_table_knows() {
    let kart = families(vec![title(0x0004_0000_0003_0600, 1, "Kart")]).remove(0);
    assert_eq!(kart.known, Known { update: Some(3 << 10 | 5 << 4), dlc: None });
    assert_eq!(kart.table.map(|row| row.publisher).as_deref(), Some("Fernhollow"));
    let bare = super::families(vec![title(0x0004_0000_0003_0600, 1, "Kart")], &Facts::default()).remove(0);
    assert_eq!((bare.known, bare.table, bare.class), (Known::default(), None, Class::Game));
    assert_eq!(bare.name, "Kart");
}

#[test]
fn without_a_table_installed_parts_still_show_whole() {
    let titles = vec![title(HUNTERS, 2700, "Hunters"), update(0x0410), dlc(0x0012_6300, 12, 14)];
    let found = super::families(titles, &Facts::default());
    assert_eq!((found.len(), found[0].parts()), (1, [Part::Whole, Part::Whole, Part::Partial]));
    let plaza = vec![title(0x0004_000E_0002_1800, 70, "Plaza update"), title(PLAZA, 9, "")];
    let found = super::families(plaza, &Facts::default());
    assert_eq!((found.len(), found[0].id, found[0].class), (1, PLAZA, Class::System), "one system app");
}

#[test]
fn names_fall_back_to_a_part_then_the_product_code() {
    let update = title(0x0004_000E_0012_6300, 50, "Update name");
    assert_eq!(families(vec![title(HUNTERS, 1, ""), update])[0].name, "Update name");
    let coded = Title { product: "CTR-P-BFGE".into(), ..title(HUNTERS, 1, "") };
    assert_eq!(families(vec![coded])[0].name, "CTR-P-BFGE");
}

#[test]
fn sorting_goes_by_name_size_or_date_either_way() {
    use crate::config::SortKey;
    let ids = |rows: &[rows::Row]| rows.iter().map(rows::Row::id).collect::<Vec<_>>();
    let family = |id| Some(rows::RowId::Family(id));
    let titles = [title(1, 5, "beta"), title(2, 9, "Alpha"), title(3, 5, "alpha")];
    let sorted =
        |titles: &[Title], order: Order| rows::rows(families(titles.to_vec()), Vec::new(), &[], &[], &[], order);
    assert_eq!(ids(&sorted(&titles, Order::default())), [None, family(2), family(3), family(1)]);
    let reversed = Order::default().reversed();
    assert_eq!(ids(&sorted(&titles, reversed)), [None, family(1), family(2), family(3)]);
    let small = titles.clone().map(|game| Title { size: if game.id == 2 { 1 } else { game.size }, ..game });
    assert_eq!(ids(&sorted(&small, Order::by(SortKey::Size))), [None, family(3), family(1), family(2)]);
    assert_eq!(ids(&sorted(&small, Order::by(SortKey::Size).reversed())), [None, family(2), family(3), family(1)]);
    let mut dated = families(titles.to_vec());
    dated[0].installed = Some(50);
    dated[2].installed = Some(70);
    let newest = rows::rows(dated.clone(), Vec::new(), &[], &[], &[], Order::by(SortKey::Date));
    assert_eq!(ids(&newest), [None, family(3), family(1), family(2)]);
    let oldest = rows::rows(dated, Vec::new(), &[], &[], &[], Order::by(SortKey::Date).reversed());
    assert_eq!(ids(&oldest), [None, family(1), family(3), family(2)]);
}

#[test]
fn removal_starts_with_the_game_and_spares_the_app() {
    let update = title(0x0004_000E_0012_6300, 50, "");
    let full = families(vec![title(HUNTERS, 1, "HUNTERS"), update.clone(), dlc(0x0012_6300, 1, 1)]);
    let on = |slot, is_on| Pick { slot, is_on };
    let all = [on(Slot::Game, true), on(Slot::Update, false), on(Slot::Dlc, false)];
    assert_eq!(full[0].picks(None), all);
    assert_eq!(full[0].picks(Some(HUNTERS)), [on(Slot::Update, true), on(Slot::Dlc, true)]);
    assert_eq!(families(vec![update])[0].picks(None), [on(Slot::Update, true)]);
    let system = Title { media: Some(Media::Nand), ..title(0x0004_0010_0002_1000, 1, "") };
    assert!(families(vec![system])[0].picks(None).is_empty());
}
