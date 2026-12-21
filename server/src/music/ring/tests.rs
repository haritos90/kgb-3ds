use super::*;
use crate::music::Codec;

const FORMAT: Format = Format { codec: Codec::Wav, rate: 44100, channels: 2, kbps: 1411, frames: None };

fn piece(start: u64) -> Piece {
    Piece { track: 0, song_seq: 1, round: 0, start, frames: BLOCK_FRAMES, format: FORMAT }
}

#[test]
fn a_full_ring_refuses_more_rather_than_overwrite() {
    let mut ring = Ring::default();
    for i in 0..BLOCKS {
        assert_eq!(ring.fill(piece(i as u64)), Ok(i));
    }
    assert_eq!(ring.free(), None);
    assert_eq!(ring.fill(piece(99)), Err(Full));
    assert_eq!(ring.len(), BLOCKS);
    // Nothing waiting was touched.
    assert!(ring.waiting().enumerate().all(|(i, (_, piece))| piece.start == i as u64));
}

#[test]
fn blocks_play_in_the_order_filled_and_wrap() {
    let mut ring = Ring::default();
    let half = BLOCKS / 2;
    for start in 0..half {
        ring.fill(piece(start as u64)).unwrap();
    }
    assert_eq!(ring.played().map(|piece| piece.start), Some(0));
    assert_eq!(ring.played().map(|piece| piece.start), Some(1));
    for start in half..(BLOCKS + 2) {
        ring.fill(piece(start as u64)).unwrap();
    }
    assert_eq!(ring.free(), None);
    let order: Vec<u64> = std::iter::from_fn(|| ring.played().map(|piece| piece.start)).collect();
    assert_eq!(order, (2..(BLOCKS as u64 + 2)).collect::<Vec<_>>());
    assert!(ring.is_empty());
    assert_eq!(ring.played(), None);
}

#[test]
fn running_dry_is_counted_not_hidden() {
    let mut ring = Ring::default();
    assert_eq!(ring.underruns(), 0);
    ring.starved();
    ring.starved();
    assert_eq!(ring.underruns(), 2);
    ring.fill(piece(0)).unwrap();
    ring.clear();
    assert!(ring.is_empty());
    assert_eq!(ring.underruns(), 2);
}

#[test]
fn clear_advances_oldest_past_in_flight_blocks() {
    let mut ring = Ring::default();
    let first = ring.fill(piece(0)).unwrap();
    assert_eq!(first, 0);
    ring.fill(piece(1)).unwrap();
    ring.clear();
    // Skips both block 0 and block 1 before reusing.
    assert_eq!(ring.free(), Some(2));
    // Clearing near the end wraps cleanly around `BLOCKS`.
    for _ in 0..BLOCKS {
        ring.clear();
    }
    assert_eq!(ring.free(), Some(2));
}
