//! Which CIA goes to the card first.

use super::*;

const CLUSTER: u64 = 32 * 1024;

#[test]
fn the_room_rounds_the_part_and_counts_two_records_the_title_and_a_margin() {
    let whole: u64 = 5 * 1024 * 1024 + 1;
    let part = whole.div_ceil(CLUSTER) * CLUSTER;
    assert_eq!(room_first(whole, whole, Some(CLUSTER)), part + 2 * CLUSTER + whole + FREE_RESERVE_BYTES);
    assert!(room_first(whole, 0, None) > room_first(whole, 0, Some(CLUSTER)), "an unknown cluster overstates");
}

#[test]
fn a_cia_shorter_than_one_checkpoint_streams() {
    let short = part::CHECKPOINT_BYTES - 1;
    assert!(!goes_to_card(short, short, u64::MAX, Some(CLUSTER)));
    let one = part::CHECKPOINT_BYTES;
    assert!(goes_to_card(one, one, u64::MAX, Some(CLUSTER)));
}

#[test]
fn a_cia_past_what_a_card_file_holds_streams() {
    assert!(goes_to_card(FAT_FILE_MAX_BYTES, 0, u64::MAX, Some(CLUSTER)));
    assert!(!goes_to_card(FAT_FILE_MAX_BYTES + 1, 0, u64::MAX, Some(CLUSTER)));
}

#[test]
fn one_byte_of_room_short_streams() {
    let whole = 8 * 1024 * 1024;
    let need = room_first(whole, whole, Some(CLUSTER));
    assert!(goes_to_card(whole, whole, need, Some(CLUSTER)));
    assert!(!goes_to_card(whole, whole, need - 1, Some(CLUSTER)));
}

#[test]
fn zero_cluster_falls_back_to_conservative_room() {
    let whole = 5 * 1024 * 1024 + 1;
    assert_eq!(room_first(whole, whole, Some(0)), room_first(whole, whole, None));
}
