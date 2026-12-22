//! Two apps of the table that name one file.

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
