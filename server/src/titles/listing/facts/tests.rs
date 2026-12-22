use std::path::{Path, PathBuf};

use super::super::console::{GAME, OTHER, UPDATE, build, console};
use super::*;
use crate::card;
use crate::catalog::Class;
use crate::games::known_table;
use crate::host::HostFs;
use crate::platform::{Media, Title};
use crate::storage::GAMES_FILE;
use crate::titles::read_all;

fn on_card(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

/// An empty card with the app's folder.
fn fresh(name: &str) -> (HostFs, PathBuf) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/listing-facts").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(on_card(&root, card::dirs::APP)).unwrap();
    (HostFs::new(&root).unwrap(), root)
}

fn place(root: &Path, table: &str) {
    std::fs::write(on_card(root, GAMES_FILE), table).unwrap();
}

fn publisher(listing: &Listing, id: u64) -> Option<String> {
    listing.facts().of(id).map(|fact| fact.publisher.to_string())
}

#[test]
fn the_reader_s_run_brings_the_facts_of_the_titles() {
    let console = console();
    let (fs, root) = fresh("run");
    place(&root, &known_table());
    let listing = Listing::new(1);
    listing.list(console.as_ref(), Some(&fs)).unwrap();
    assert!(!listing.facts().has_table(), "the list does not wait for them");
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!(publisher(&listing, GAME).as_deref(), Some("Fernhollow"));
    assert_eq!((publisher(&listing, OTHER), listing.facts().class(OTHER)), (None, None), "not installed");
    assert!(!listing.wants_reader_now());
}

#[test]
fn a_new_table_replaces_the_facts_without_a_restart() {
    let console = console();
    let (fs, root) = fresh("replaced");
    let listing = Listing::new(1);
    listing.list(console.as_ref(), Some(&fs)).unwrap();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!((listing.facts().has_table(), publisher(&listing, GAME)), (false, None));
    let stamp = listing.stamp();
    place(&root, &known_table());
    assert!(!listing.wants_reader_now());
    listing.table_changed();
    assert!(listing.wants_reader_now() && !listing.is_new_list(), "the table alone, no scan");
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!((publisher(&listing, GAME).as_deref(), listing.stamp()), (Some("Fernhollow"), stamp + 1));
    listing.table_changed();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!(listing.stamp(), stamp + 1, "the same table changes nothing");
    place(&root, &known_table().replace("Fernhollow", "Fernhollow Games"));
    listing.table_changed();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!(publisher(&listing, GAME).as_deref(), Some("Fernhollow Games"));
}

#[test]
fn a_new_table_of_the_same_size_and_time_is_read_too() {
    let console = console();
    let (fs, root) = fresh("same-stamp");
    place(&root, &known_table());
    let listing = Listing::new(1);
    listing.list(console.as_ref(), Some(&fs)).unwrap();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    let path = on_card(&root, GAMES_FILE);
    let written = std::fs::metadata(&path).unwrap().modified().unwrap();
    place(&root, &known_table().replace("Fernhollow", "Hollowfern"));
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(written).unwrap();
    listing.table_changed();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!(publisher(&listing, GAME).as_deref(), Some("Hollowfern"));
}

#[test]
fn a_title_installed_or_inserted_later_gets_its_facts() {
    let console = console();
    let (fs, root) = fresh("later");
    place(&root, &known_table());
    let listing = Listing::new(1);
    listing.list(console.as_ref(), Some(&fs)).unwrap();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    console.install(build(OTHER, Media::Sd, 0));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert!(publisher(&listing, OTHER).is_some());
    let card = 0x0004_0000_0012_3400;
    listing.set_card(Some(Title { id: card, ..Title::default() }));
    assert!(listing.wants_reader_now());
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!(publisher(&listing, card).as_deref(), Some("Brindle Works"));
    listing.set_card(None);
    assert!(!listing.wants_reader_now(), "an empty slot needs none");
}

#[test]
fn a_damaged_table_tells_nothing_and_a_mended_one_does() {
    let console = console();
    let (fs, root) = fresh("damaged");
    place(&root, "title\nnot a table\n");
    let listing = Listing::new(1);
    listing.list(console.as_ref(), Some(&fs)).unwrap();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!((listing.facts().has_table(), listing.facts().class(UPDATE)), (false, None));
    place(&root, &known_table());
    listing.table_changed();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    assert_eq!(listing.facts().class(UPDATE), Some(Class::Game));
}

#[test]
fn a_table_that_will_not_open_keeps_the_facts_read_before() {
    let console = console();
    let (fs, root) = fresh("unreadable");
    place(&root, &known_table());
    let listing = Listing::new(1);
    listing.list(console.as_ref(), Some(&fs)).unwrap();
    read_all(&listing, console.as_ref(), Some(&fs), None);
    listing.table_changed();
    listing.check_facts(None);
    assert_eq!(publisher(&listing, GAME).as_deref(), Some("Fernhollow"));
    assert!(!listing.wants_reader_now(), "it waits for the next change");
}
