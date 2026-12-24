//! Parts and records on a made-up card.

use std::path::PathBuf;

use super::*;
use crate::host::HostFs;
use crate::install::link::proof::Validator;
use crate::install::link::record::Landing;
use crate::install::link::record::tests::first_layout;

const LINK: &str = "http://192.168.1.20/dl/app.cia";

struct Card {
    fs: Arc<dyn Fs>,
    root: PathBuf,
}

impl Drop for Card {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

fn card(name: &str) -> Card {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(format!("part-{name}"));
    std::fs::remove_dir_all(&root).ok();
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(&root).unwrap());
    card::ensure_dirs(fs.as_ref(), DOWNLOADS).unwrap();
    Card { fs, root }
}

fn record(flushed: u64) -> Record {
    let (validator, hop) = (Some(Validator::Tag("\"v1\"".into())), Some([3; 32]));
    let length = 64 * SAFE_BLOCK_BYTES;
    Record { link: LINK.into(), landing: Landing::Install, length, validator, flushed, hop, is_whole_link: true }
}

/// A part of `size` bytes and a record naming `flushed`.
fn kept(card: &Card, size: u64, flushed: u64) -> String {
    let id = id_of(LINK);
    let mut file = card.fs.create(&data_path(&id), None).unwrap();
    file.write(&vec![9; size as usize]).unwrap();
    file.finish().unwrap();
    write_record(card.fs.as_ref(), &id, &record(flushed)).unwrap();
    id
}

fn size(card: &Card, path: &str) -> Option<u64> {
    card::metadata(card.fs.as_ref(), path).unwrap().map(|entry| entry.size)
}

#[test]
fn names_are_short_whatever_the_link() {
    let long = format!("http://192.168.1.20/{}.cia", "n".repeat(255));
    for link in [LINK, long.as_str()] {
        let id = id_of(link);
        assert!(is_id(&id), "{id}");
        assert_eq!(paths::name(&data_path(&id)).len(), ID_BYTES * 2 + DATA_ENDING.len());
        assert_eq!(paths::name(&record_path(&id)).len(), ID_BYTES * 2 + RECORD_ENDING.len());
    }
    assert_ne!(id_of(LINK), id_of(&long));
}

#[test]
fn a_part_is_cut_back_to_whole_blocks_of_what_was_flushed() {
    let card = card("cut");
    let id = kept(&card, 3 * SAFE_BLOCK_BYTES + 77, 2 * SAFE_BLOCK_BYTES + 5);
    let taken = take_up(card.fs.as_ref(), &id, LINK).unwrap().unwrap();
    assert_eq!(taken.safe, 2 * SAFE_BLOCK_BYTES);
    assert_eq!(size(&card, &data_path(&id)), Some(2 * SAFE_BLOCK_BYTES));
    assert_eq!(read_record(card.fs.as_ref(), &id).unwrap().flushed, 2 * SAFE_BLOCK_BYTES);
}

#[test]
fn a_record_naming_more_than_the_part_starts_again() {
    let card = card("longer");
    let id = kept(&card, SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES);
    assert!(take_up(card.fs.as_ref(), &id, LINK).unwrap().is_none());
    assert_eq!((size(&card, &data_path(&id)), size(&card, &record_path(&id))), (None, None));
}

#[test]
fn less_than_a_block_starts_again() {
    let card = card("short");
    let id = kept(&card, SAFE_BLOCK_BYTES, SAFE_BLOCK_BYTES - 1);
    assert!(take_up(card.fs.as_ref(), &id, LINK).unwrap().is_none());
    assert_eq!(size(&card, &data_path(&id)), None);
}

#[test]
fn a_damaged_or_missing_record_starts_again() {
    let card = card("damaged");
    let id = kept(&card, 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES);
    card::write_whole(card.fs.as_ref(), &record_path(&id), b"KGBd\x01 not a record").unwrap();
    assert!(take_up(card.fs.as_ref(), &id, LINK).unwrap().is_none());
    assert_eq!(size(&card, &data_path(&id)), None, "the part goes with it");
    let id = kept(&card, 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES);
    card.fs.remove_file(&record_path(&id)).unwrap();
    assert!(take_up(card.fs.as_ref(), &id, LINK).unwrap().is_none());
    assert_eq!(size(&card, &data_path(&id)), None);
}

#[test]
fn a_record_set_aside_by_a_cut_swap_is_read() {
    let card = card("aside");
    let id = kept(&card, 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES);
    card.fs.rename(&record_path(&id), &card::aside_path(&record_path(&id))).unwrap();
    assert_eq!(read_record(card.fs.as_ref(), &id), Some(record(2 * SAFE_BLOCK_BYTES)));
}

#[test]
fn another_link_never_takes_a_part_up() {
    let card = card("other");
    let id = kept(&card, 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES);
    assert!(take_up(card.fs.as_ref(), &id, "http://192.168.1.20/dl/other.cia").unwrap().is_none());
}

#[test]
fn an_older_record_is_never_taken_up_but_stays_until_replaced() {
    let card = card("older");
    let id = kept(&card, 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES);
    let older = first_layout(&record(2 * SAFE_BLOCK_BYTES));
    card::write_whole(card.fs.as_ref(), &record_path(&id), &older).unwrap();
    assert!(take_up(card.fs.as_ref(), &id, LINK).unwrap().is_none());
    assert_eq!(size(&card, &data_path(&id)), Some(2 * SAFE_BLOCK_BYTES));
}

#[test]
fn start_reads_sound_parts_and_clears_the_rest() {
    let card = card("start");
    let id = kept(&card, 2 * SAFE_BLOCK_BYTES, SAFE_BLOCK_BYTES);
    let fs = card.fs.as_ref();
    let lone = paths::join(DOWNLOADS, &format!("{}{RECORD_ENDING}", "A".repeat(ID_BYTES * 2)));
    card::write_whole(fs, &lone, &record(0).encode().unwrap()).unwrap();
    let blank = paths::join(DOWNLOADS, &format!("{}{DATA_ENDING}", "B".repeat(ID_BYTES * 2)));
    fs.create(&blank, None).unwrap().finish().unwrap();
    let other = paths::join(DOWNLOADS, "notes.txt");
    fs.create(&other, None).unwrap().finish().unwrap();
    assert_eq!(read_all(fs, 8), vec![(id, record(SAFE_BLOCK_BYTES), 2 * SAFE_BLOCK_BYTES)]);
    assert_eq!((size(&card, &lone), size(&card, &blank)), (None, None), "half a download goes");
    assert_eq!(size(&card, &other), Some(0), "a name not ours stays");
}

#[test]
fn checkpoints_flush_then_record_every_block_of_bytes() {
    let card = card("checkpoints");
    let id = id_of(LINK);
    let tally = Tally::starting_at(0);
    let file = card.fs.create(&data_path(&id), None).unwrap();
    let record = Some(record(0));
    let mut writer = Checkpointed { file, fs: card.fs.clone(), id: id.clone(), record, tally: tally.clone(), since: 0 };
    let flushed = || read_record(card.fs.as_ref(), &id).map(|record| record.flushed);
    writer.write(&vec![1; (CHECKPOINT_BYTES - 1) as usize]).unwrap();
    assert_eq!(flushed(), None, "no checkpoint before its bytes");
    writer.write(&[1; 2]).unwrap();
    assert_eq!(flushed(), Some(CHECKPOINT_BYTES + 1));
    writer.write(&[1; 3]).unwrap();
    assert_eq!(tally.held(), CHECKPOINT_BYTES + 4);
    writer.sync().unwrap();
    assert_eq!(flushed(), Some(CHECKPOINT_BYTES + 4), "a catchable stop records all");
}

/// The first `bytes` of a `flushed` record, written at `path`.
fn cut_record(card: &Card, path: &str, flushed: u64, bytes: usize) {
    let encoded = record(flushed).encode().unwrap();
    let mut file = card.fs.create(path, None).unwrap();
    file.write(&encoded[..bytes.min(encoded.len())]).unwrap();
    file.finish().unwrap();
}

#[test]
fn a_stop_at_each_point_of_a_checkpoint_leaves_a_record_to_trust() {
    let (old, new) = (2 * SAFE_BLOCK_BYTES, 4 * SAFE_BLOCK_BYTES);
    let card = card("stops");
    let fs = card.fs.as_ref();
    let id = id_of(LINK);
    let (path, beside, aside) =
        (record_path(&id), card::part_path(&record_path(&id)), card::aside_path(&record_path(&id)));
    let safe = || take_up(fs, &id, LINK).unwrap().map(|kept| kept.safe);
    // Before the flush, or the new record half written beside.
    kept(&card, new, old);
    cut_record(&card, &beside, new, 40);
    assert_eq!(safe(), Some(old));
    // The old record aside, the new not yet in place.
    kept(&card, new, old);
    cut_record(&card, &beside, new, usize::MAX);
    fs.rename(&path, &aside).unwrap();
    assert_eq!(safe(), Some(old));
    // The new record in place, the old one still aside.
    kept(&card, new, new);
    cut_record(&card, &aside, old, usize::MAX);
    assert_eq!(safe(), Some(new));
    write_record(fs, &id, &record(new)).unwrap();
    assert_eq!(size(&card, &aside), None, "the next record write clears it");
    // An earlier build's name for the record beside.
    let [_, older] = card::part_paths(&path);
    cut_record(&card, &beside, new, 40);
    cut_record(&card, &older, new, 40);
    remove(fs, &id);
    for leftover in [path, beside, older, aside, data_path(&id)] {
        assert_eq!(size(&card, &leftover), None, "{leftover}");
    }
}

#[test]
fn a_finished_validated_part_keeps_its_whole_length() {
    let card = card("whole-valid");
    // Finished validated CIA not aligned to a safe block.
    let unaligned = 2 * SAFE_BLOCK_BYTES + 777;
    let whole_cia = Record { length: unaligned, flushed: unaligned, ..record(unaligned) };
    assert_eq!(usable(&whole_cia), unaligned);
    // Finished validated program smaller than one safe block.
    let small = 64 * 1024;
    let id = id_of(LINK);
    let mut file = card.fs.create(&data_path(&id), None).unwrap();
    file.write(&vec![3; small as usize]).unwrap();
    file.finish().unwrap();
    let small_rec =
        Record { landing: Landing::Place("/3ds/app.3dsx".into()), length: small, flushed: small, ..record(small) };
    write_record(card.fs.as_ref(), &id, &small_rec).unwrap();
    assert_eq!(usable(&small_rec), small);
    assert_eq!(read_all(card.fs.as_ref(), 4).len(), 1);
    assert_eq!(take_up(card.fs.as_ref(), &id, LINK).unwrap().map(|kept| kept.safe), Some(small));
    assert_eq!(size(&card, &data_path(&id)), Some(small));
}

#[test]
fn an_orphan_record_without_a_part_is_removed() {
    let card = card("orphan-info");
    let fs = card.fs.as_ref();
    let id = id_of(LINK);
    write_record(fs, &id, &record(2 * SAFE_BLOCK_BYTES)).unwrap();
    assert!(take_up(fs, &id, LINK).unwrap().is_none());
    assert_eq!(size(&card, &record_path(&id)), None);
    write_record(fs, &id, &record(2 * SAFE_BLOCK_BYTES)).unwrap();
    fs.mkdir(&data_path(&id)).unwrap();
    assert!(take_up(fs, &id, LINK).unwrap().is_none());
    assert_eq!(size(&card, &record_path(&id)), None);
}
