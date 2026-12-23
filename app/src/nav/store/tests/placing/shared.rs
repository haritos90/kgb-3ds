//! Two apps of the table that name one file.

use super::every::{BOTH, THREE, made, stood, trio};
use super::*;

fn standings(bench: &mut Bench) -> Vec<(String, Standing)> {
    let mut standings = names(bench);
    standings.sort_by(|one, other| one.0.cmp(&other.0));
    standings
}

#[test]
fn a_file_that_two_apps_name_marks_only_the_one_the_store_installed() {
    let fork = Made { name: "Lantern Fork", ..lantern("") };
    let sd = crate::tests::card("store-shared-file");
    sd.mkdirs("/3ds/lantern").unwrap();
    sd.write_all(LANTERN, b"mine").unwrap();
    let mut bench = placed_over(sd, &[lantern(""), fork], &[("lantern.3dsx", b"new")], &unchecked());
    let both = |fork, own| vec![("Lantern Fork".to_string(), fork), ("Lantern Sync".to_string(), own)];
    assert_eq!(standings(&mut bench), both(Standing::Absent, Standing::Absent), "the file proves neither");
    move_to(&mut bench, "Lantern Sync");
    run(&mut bench, "Install");
    finish(&mut bench);
    assert_eq!(standings(&mut bench), both(Standing::Absent, Standing::Installed));
}

#[test]
fn a_file_of_two_apps_is_updated_by_either_and_stays_for_the_other() {
    let two = "/3ds/two.3dsx";
    let fork = made("Birch Fork", "three", THREE, &[download("two", two)]);
    let mut bench = stood("store-shared-remove", &trio(fork), &[BOTH[0], BOTH[1], "Birch Fork"]);
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer(&mut bench, Key::B);
    for (app, other) in [("Birch Two", "Birch Fork"), ("Birch Fork", "")] {
        move_to(&mut bench, app);
        option(&mut bench, "Remove");
        let sheet = prompt(&mut bench);
        let stays = lines(&sheet).contains(&"Stays for other apps: two.3dsx");
        assert_eq!(stays, !other.is_empty(), "{sheet:?}");
        let is_named = page(&mut bench).iter().any(|(_, value)| *value == format!("{other} · {two}"));
        assert_eq!(is_named, stays);
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!(on_card(&bench, two).is_some(), stays, "{app}");
    }
}
