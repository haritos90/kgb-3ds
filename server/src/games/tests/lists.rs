//! The play later list.

use std::sync::Mutex;

use super::*;
use crate::games::play_later::{self, ENTRIES_MAX, Entry, Refusal};
use crate::lock::LockExt;
use crate::storage::PLAY_LATER_FILE;

const FIRST: u64 = 0x0004_0000_0010_0000;

/// Tests changing a list take turns: one counter is shared.
static ALONE: Mutex<()> = Mutex::new(());

fn ids(fs: &HostFs) -> Vec<u64> {
    play_later::entries(fs).unwrap().iter().map(|entry| entry.id).collect()
}

#[test]
fn titles_are_added_once_removed_and_kept_across_starts() {
    let _alone = ALONE.locked();
    let (fs, root) = card("later");
    let none = TitleIds::default();
    assert!(play_later::entries(&fs).unwrap().is_empty() && !play_later::ids(&fs).unwrap().contains(FIRST));
    assert!(play_later::add(&fs, FIRST, "Quarrel Bay", 100, &none).unwrap());
    assert!(!play_later::add(&fs, FIRST, "Quarrel Bay", 200, &none).unwrap());
    assert!(play_later::add(&fs, FIRST + 0x100, "Second\tLine\nBreak", 300, &none).unwrap());
    let again = HostFs::new(&root).unwrap();
    let entries = play_later::entries(&again).unwrap();
    assert_eq!(entries[0], Entry { id: FIRST + 0x100, added: 300, name: "Second Line Break".into() });
    assert_eq!(entries[1], Entry { id: FIRST, added: 100, name: "Quarrel Bay".into() });
    assert!(play_later::remove(&again, FIRST).unwrap() && !play_later::remove(&again, FIRST).unwrap());
    assert_eq!(ids(&fs), [FIRST + 0x100]);
    assert!(play_later::ids(&fs).unwrap().contains(FIRST + 0x100) && !play_later::ids(&fs).unwrap().contains(FIRST));
    let leftovers = std::fs::read_dir(root.join("3ds/kgb")).unwrap().count();
    assert_eq!(leftovers, 1, "only the list itself stays");
}

#[test]
fn a_save_cut_between_its_renames_loses_no_title() {
    let _alone = ALONE.locked();
    let (fs, root) = card("later-cut");
    let none = TitleIds::default();
    play_later::add(&fs, FIRST, "Quarrel Bay", 100, &none).unwrap();
    let cut = || {
        let aside = crate::card::aside_path(PLAY_LATER_FILE);
        std::fs::rename(on_card(&root, PLAY_LATER_FILE), on_card(&root, &aside)).unwrap();
    };
    cut();
    assert_eq!(ids(&fs), [FIRST]);
    cut();
    assert!(play_later::ids(&fs).unwrap().contains(FIRST));
    cut();
    assert!(play_later::add(&fs, FIRST + 0x100, "Second", 200, &none).unwrap());
    assert_eq!(ids(&fs), [FIRST + 0x100, FIRST]);
}

#[test]
fn an_installed_title_is_refused_and_the_list_has_a_limit() {
    let _alone = ALONE.locked();
    let (fs, _) = card("later-limit");
    let installed = TitleIds::new([FIRST]);
    assert!(matches!(play_later::add(&fs, FIRST, "Owned", 1, &installed), Err(Refusal::Installed)));
    for at in 1..=ENTRIES_MAX as u64 {
        let name = "Ж".repeat(200);
        assert!(play_later::add(&fs, FIRST + (at << 8), &name, at, &installed).unwrap());
    }
    let full = play_later::add(&fs, FIRST + 0xFFFF00, "One Too Many", 9, &installed);
    assert!(matches!(full, Err(Refusal::Full)));
    let entries = play_later::entries(&fs).unwrap();
    assert_eq!(entries.len(), ENTRIES_MAX);
    assert!(entries.iter().all(|entry| entry.name.len() <= play_later::NAME_MAX_BYTES && entry.name.starts_with('Ж')));
    assert!(!play_later::add(&fs, FIRST + 0x100, "Listed Already", 1, &installed).unwrap());
}

#[test]
fn rubbish_and_a_cut_line_are_skipped_and_the_last_added_leads() {
    let _alone = ALONE.locked();
    let (fs, root) = card("later-rubbish");
    let lines = [
        "0004000000100000\t500\tMorning Tide",
        "not a title\t1\tRubbish",
        "0004000000100100\tsoon\tNo Time",
        "0004000000100200\t900\t",
        "0004000000100000\t700\tSame Title Again",
        "0004000000100300\t100\tEarliest Entry\r",
        "0004000000100400\t300\tCut Off Na",
    ];
    let text = lines.join("\n");
    std::fs::write(on_card(&root, PLAY_LATER_FILE), &text.as_bytes()[..text.len() - 2]).unwrap();
    let entries = play_later::entries(&fs).unwrap();
    let order: Vec<(u64, &str)> = entries.iter().map(|entry| (entry.added, entry.name.as_str())).collect();
    assert_eq!(order, [(300, "Cut Off"), (100, "Earliest Entry"), (900, ""), (500, "Morning Tide")]);
    std::fs::write(on_card(&root, PLAY_LATER_FILE), "0004000000100500\t12").unwrap();
    assert_eq!(play_later::entries(&fs).unwrap()[0].added, 12);
    std::fs::write(on_card(&root, PLAY_LATER_FILE), "00040000001005").unwrap();
    assert!(play_later::entries(&fs).unwrap().is_empty());
}

#[test]
fn the_listing_joins_the_table_and_what_is_installed() {
    let _alone = ALONE.locked();
    let (fs, root) = card("later-listing");
    let none = TitleIds::default();
    let missing = 0x0004_0000_0FFF_FF00;
    play_later::add(&fs, fixture::id(1), "Kept Name", 10, &none).unwrap();
    play_later::add(&fs, missing, "Gone From Table", 20, &none).unwrap();
    let installed = TitleIds::new([fixture::id(1)]);
    let without = play_later::listing(&fs, None, &installed).unwrap();
    assert!(!without.has_table && without.marked.iter().all(|marked| marked.game.is_none()));
    assert_eq!(without.marked.iter().map(|marked| marked.is_installed).collect::<Vec<_>>(), [false, true]);
    place(&root, fixture::table().as_bytes());
    let with = play_later::listing(&fs, None, &installed).unwrap();
    assert!(with.has_table);
    let [newest, oldest] = &with.marked[..] else { panic!("two titles listed") };
    assert_eq!((newest.entry.id, newest.game.as_ref()), (missing, None));
    let game = oldest.game.as_ref().unwrap();
    assert_eq!((game.name.clone(), oldest.entry.name.as_str()), (fixture::name(1), "Kept Name"));
    assert!(oldest.is_installed && play_later::ids(&fs).unwrap().contains(fixture::id(1)));
    place(&root, b"title\tname\n");
    assert!(!play_later::listing(&fs, None, &installed).unwrap().has_table);
}

#[test]
fn the_listing_joins_alike_with_and_without_the_index() {
    let _alone = ALONE.locked();
    let (fs, root, catalogue) = indexed("later-index", fixture::table().as_bytes());
    let none = TitleIds::default();
    for (added, row) in [200, 7, 350, 31].into_iter().enumerate() {
        play_later::add(&fs, fixture::id(row), "Kept", added as u64, &none).unwrap();
    }
    let by_index = play_later::listing(&fs, Some(&catalogue), &none).unwrap();
    assert_eq!(by_index, play_later::listing(&fs, None, &none).unwrap());
    let names: Vec<_> = by_index.marked.iter().map(|marked| marked.game.as_ref().unwrap().name.clone()).collect();
    assert_eq!(names, [31, 350, 7, 200].map(fixture::name), "newest first");
    std::fs::write(on_card(&root, GAMES_INDEX_FILE), "gone").unwrap();
    assert_eq!(play_later::listing(&fs, Some(&catalogue), &none).unwrap(), by_index);
    assert_eq!(play_later::ids(&fs).unwrap(), TitleIds::new([200, 7, 350, 31].map(fixture::id)));
}

#[test]
fn the_turn_moves_with_each_change_and_only_then() {
    let _alone = ALONE.locked();
    let (fs, _) = card("later-turn");
    let installed = TitleIds::new([FIRST + 1]);
    let start = play_later::turn();
    assert!(play_later::add(&fs, FIRST, "Quarrel Bay", 1, &installed).unwrap());
    let added = play_later::turn();
    assert_ne!(added, start);
    assert!(!play_later::add(&fs, FIRST, "Quarrel Bay", 2, &installed).unwrap());
    assert!(play_later::add(&fs, FIRST + 1, "Owned", 2, &installed).is_err());
    assert!(!play_later::remove(&fs, FIRST + 2).unwrap());
    play_later::listing(&fs, None, &installed).unwrap();
    assert_eq!(play_later::turn(), added);
    assert!(play_later::remove(&fs, FIRST).unwrap());
    assert_ne!(play_later::turn(), added);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test adds from two threads")]
fn adds_at_once_from_two_threads_lose_nothing() {
    const EACH: u64 = 40;
    let _alone = ALONE.locked();
    let (fs, root) = card("later-race");
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for side in 0..2 {
            let (fs, start) = (&fs, &start);
            scope.spawn(move || {
                start.wait();
                for at in 0..EACH {
                    let added = play_later::add(fs, FIRST + side * 0x1000 + at, "Tandem", at, &TitleIds::default());
                    assert!(added.unwrap());
                }
            });
        }
    });
    let mut listed = ids(&fs);
    listed.sort_unstable();
    let both = |side: u64| (0..EACH).map(move |at| FIRST + side * 0x1000 + at);
    assert_eq!(listed, both(0).chain(both(1)).collect::<Vec<_>>());
    assert_eq!(std::fs::read_dir(on_card(&root, crate::card::dirs::APP)).unwrap().count(), 1);
}

#[test]
fn a_list_that_cannot_be_read_is_left_as_it_is() {
    let _alone = ALONE.locked();
    let (fs, root) = card("later-large");
    let path = on_card(&root, PLAY_LATER_FILE);
    let text = "0004000000100000\t500\tMorning Tide\n".repeat(2000);
    std::fs::write(&path, &text).unwrap();
    let refused = play_later::add(&fs, FIRST + 1, "Late", 1, &TitleIds::default());
    assert!(matches!(refused, Err(Refusal::Card(_))));
    assert!(play_later::remove(&fs, FIRST).is_err() && play_later::entries(&fs).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}
