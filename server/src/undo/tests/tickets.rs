use super::super::*;
use super::{Card, LIMIT, MB, deleted, make_room};

const TITLE: u64 = 0x0004_0000_0019_4F00;
const TICKET_BYTES: usize = 0x350;

/// A ticket copy kept as its own entry; its id.
fn kept_ticket(card: &Card, state: &State) -> u32 {
    let items = vec![Item::ticket(TITLE, TICKET_BYTES as u64)];
    let mut keeping = Keeping::plan(card, state, LIMIT, items).unwrap().unwrap();
    keeping.write(0, &[7u8; TICKET_BYTES]).unwrap();
    keeping.close(None).unwrap().unwrap()
}

fn ids(card: &Card, state: &State) -> Vec<u32> {
    entries(card, state).unwrap().iter().map(|entry| entry.id).collect()
}

/// Deletes a file of `bytes` at `path` into the space.
fn big(card: &Card, state: &State, path: &str, bytes: u64) -> u32 {
    card.sized(path, bytes);
    deleted(card, state, LIMIT, &[path]).unwrap()
}

#[test]
fn ticket_copies_outlast_the_size_limit() {
    let (card, state) = Card::new("tickets-size");
    let ticket = kept_ticket(&card, &state);
    let limit = 64 * MB;
    let made: Vec<u32> = (0..3)
        .map(|n| {
            let path = format!("/big{n}.bin");
            card.sized(&path, 30 * MB);
            deleted(&card, &state, limit, &[path.as_str()]).unwrap()
        })
        .collect();
    assert_eq!(ids(&card, &state), [ticket, made[1], made[2]]);
}

#[test]
fn ticket_copies_outlast_the_entry_count_and_do_not_count() {
    let (card, state) = Card::new("tickets-count");
    let ticket = kept_ticket(&card, &state);
    for n in 0..=ENTRIES_MAX {
        let moved = Item::moved(&format!("/a{n}.txt"), &format!("/b{n}.txt"), false);
        note_moves(&card, &state, vec![moved], None).unwrap();
    }
    let kept = ids(&card, &state);
    assert_eq!((kept.len(), kept[0]), (ENTRIES_MAX + 1, ticket));
}

#[test]
fn ticket_copies_stay_when_the_space_shrinks_or_turns_off() {
    let (card, state) = Card::new("tickets-shrink");
    let ticket = kept_ticket(&card, &state);
    let other = big(&card, &state, "/big.bin", 20 * MB);
    assert_eq!(leaving(&card, &state, 10 * MB).unwrap(), Leaving { entries: 1, bytes: 20 * MB });
    sweep(&card, &state, 10 * MB).unwrap();
    assert_eq!(ids(&card, &state), [ticket]);
    let again = big(&card, &state, "/again.bin", MB);
    sweep(&card, &state, 0).unwrap();
    assert_eq!(ids(&card, &state), [ticket]);
    assert!(other != again && card.has(&format!("{}/{ticket}", crate::card::dirs::UNDO)));
}

#[test]
fn room_is_never_made_from_ticket_copies() {
    let (mut card, state) = Card::new("tickets-room");
    card.capacity = Some(100 * MB);
    let ticket = kept_ticket(&card, &state);
    big(&card, &state, "/big.bin", 20 * MB);
    let free = card.space().unwrap().free;
    assert_eq!(make_room(&card, &state, free + 40 * MB).unwrap(), free);
    assert_eq!(ids(&card, &state).len(), 2);
    assert!(make_room(&card, &state, free + 10 * MB).unwrap() >= free + 10 * MB);
    assert_eq!(ids(&card, &state), [ticket]);
}

#[test]
fn a_full_card_keeps_the_ticket_copies_and_refuses_the_new_entry() {
    let (mut card, state) = Card::new("tickets-full");
    let ticket = kept_ticket(&card, &state);
    card.write("/doomed.txt", "bye");
    card.capacity = Some(Card::used(&card.root));
    let item = Item::stored(Kind::Deleted, "/doomed.txt", false, 3);
    assert!(Keeping::plan(&card, &state, LIMIT, vec![item]).is_err());
    assert_eq!(ids(&card, &state), [ticket]);
}

#[test]
fn only_a_forget_warned_of_tickets_takes_a_ticket_copy() {
    let (card, state) = Card::new("tickets-forget");
    let ticket = kept_ticket(&card, &state);
    assert_eq!(entries(&card, &state).unwrap()[0].tickets(), 1);
    let refused = forget(&card, &state, ticket, Warned::No).unwrap_err();
    assert_eq!(Failure::carried(&refused), Some(Failure::UndoHoldsTickets));
    assert_eq!(ids(&card, &state), [ticket]);
    forget(&card, &state, ticket, Warned::OfTickets).unwrap();
    assert!(ids(&card, &state).is_empty());
}

#[test]
fn a_ticket_copy_cut_off_before_its_index_is_picked_up_and_still_kept() {
    let (mut card, state) = Card::new("tickets-adopt");
    let items = vec![Item::ticket(TITLE, TICKET_BYTES as u64)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.write(0, &[7u8; TICKET_BYTES]).unwrap();
    // The power goes before the index is written.
    drop(keeping);
    sweep(&card, &state, 0).unwrap();
    let adopted = entries(&card, &state).unwrap();
    assert_eq!(adopted.iter().map(Entry::tickets).collect::<Vec<_>>(), [1]);
    card.is_index_stuck = true;
    let items = vec![Item::ticket(TITLE, TICKET_BYTES as u64)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.write(0, &[8u8; TICKET_BYTES]).unwrap();
    assert!(keeping.close(None).is_err());
    card.is_index_stuck = false;
    sweep(&card, &state, 0).unwrap();
    assert_eq!(entries(&card, &state).unwrap().iter().map(Entry::tickets).collect::<Vec<_>>(), [1, 1]);
}
