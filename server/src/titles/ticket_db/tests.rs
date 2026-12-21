use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::inner_fat::key_hash;
use super::*;
use crate::failure::Fault;
use crate::platform::RawTicket;
use crate::titles::tickets::title_of;

const HUNTERS: u64 = 0x0004_0000_0012_6300;
const HUNTERS_UPDATE: u64 = 0x0004_000E_0012_6300;
const HUNTERS_DLC: u64 = 0x0004_008C_0012_6300;
/// A title with a large file of its own.
const OTHER: u64 = 0x0004_0000_0003_0800;
/// RSA-2048 with SHA-256, as the shop signs.
const SIGNATURE_TYPE: u32 = 0x10004;
const SIGNATURE_BYTES: usize = 0x140;
const TITLE_ID_AT: usize = 0x9C;
/// Blocks of the file system and of DIFF level 3.
const BLOCK_BYTES: usize = 0x80;
const BLOCK_SHIFT: u32 = 7;
/// Blocks per run of a file, in turn.
const RUN_BLOCKS: [usize; 3] = [2, 1, 3];
const BUCKETS: u32 = 2;
const ROOT: u32 = 1;
const FLAG: u32 = 1 << 31;
const ENTRY_BYTES: usize = 0x2C;
/// Where the builders put parts.
const BUCKETS_AT: usize = 0x88;
const FAT_AT: usize = 0x100;
const PRIMARY_TABLE: usize = 0x200;
const SECONDARY_TABLE: usize = 0x300;
const PARTITION: usize = 0x500;
/// IVFC level 4 starts this far into DPFS level 3.
const DATA_IN_LEVEL3: usize = 0x100;
const LEVEL2_SHIFT: u32 = 2;
const FILLER: u8 = 0xEE;

/// Counts reads and their bytes; read number `failing` fails.
#[derive(Default)]
struct Probe {
    reads: AtomicU32,
    bytes: AtomicU64,
    failing: Option<u32>,
}

struct Image {
    bytes: Arc<Vec<u8>>,
    probe: Arc<Probe>,
}

impl FileRead for Image {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if Some(self.probe.reads.fetch_add(1, Ordering::Relaxed)) == self.probe.failing {
            return Err(io::Error::other("worn out"));
        }
        let rest = self.bytes.get(offset as usize..).unwrap_or_default();
        let n = buffer.len().min(rest.len());
        buffer[..n].copy_from_slice(&rest[..n]);
        self.probe.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn image(bytes: &[u8], probe: &Arc<Probe>) -> Box<dyn FileRead> {
    Box::new(Image { bytes: Arc::new(bytes.to_vec()), probe: probe.clone() })
}

fn put(bytes: &mut [u8], at: usize, field: &[u8]) {
    bytes[at..at + field.len()].copy_from_slice(field);
}

fn set_bit(bitmap: &mut [u8], index: usize, is_set: bool) {
    let at = index / 32 * 4;
    let mask = 1u32 << (31 - index % 32);
    let word = u32::from_le_bytes(bitmap[at..at + 4].try_into().unwrap());
    put(bitmap, at, &(if is_set { word | mask } else { word & !mask }).to_le_bytes());
}

/// A shop ticket with `index_bytes` of content index.
fn ticket(title: u64, id: u64, index_bytes: u32) -> Vec<u8> {
    let mut bytes = vec![0x5A; SIGNATURE_BYTES + CONTENT_INDEX_AT + index_bytes as usize];
    put(&mut bytes, 0, &SIGNATURE_TYPE.to_be_bytes());
    put(&mut bytes, SIGNATURE_BYTES + TICKET_ID_AT, &id.to_be_bytes());
    put(&mut bytes, SIGNATURE_BYTES + TITLE_ID_AT, &title.to_be_bytes());
    let length_at = SIGNATURE_BYTES + CONTENT_INDEX_AT + CONTENT_INDEX_BYTES_AT;
    put(&mut bytes, length_at, &index_bytes.to_be_bytes());
    bytes
}

/// A title's ticket list.
fn list(tickets: &[&[u8]]) -> Vec<u8> {
    let body = tickets.concat();
    [&(tickets.len() as u32).to_le_bytes()[..], &(body.len() as u32).to_le_bytes(), &body].concat()
}

/// A BDRI image and where its file entries start.
struct Bdri {
    bytes: Vec<u8>,
    entries_at: usize,
}

/// `files` in runs, interleaved and placed last run first.
fn bdri(files: &[(u64, Vec<u8>)], decoy: u64) -> Bdri {
    let entry_blocks = ((files.len() + 1) * ENTRY_BYTES).div_ceil(BLOCK_BYTES);
    let runs_of = |bytes: &[u8]| -> Vec<usize> {
        let cut = |left: &mut usize, run: &usize| {
            let length = (*run).min(*left);
            *left -= length;
            (length > 0).then_some(length)
        };
        let blocks = bytes.len().div_ceil(BLOCK_BYTES);
        RUN_BLOCKS.iter().cycle().take(blocks).scan(blocks, cut).collect()
    };
    let runs: Vec<Vec<usize>> = files.iter().map(|(_, bytes)| runs_of(bytes)).collect();
    let rounds = runs.iter().map(Vec::len).max().unwrap_or(0);
    let mut order: Vec<(usize, usize)> =
        (0..rounds).flat_map(|round| (0..files.len()).map(move |file| (file, round))).collect();
    order.retain(|(file, round)| *round < runs[*file].len());
    order.reverse();
    let mut starts: Vec<Vec<usize>> = runs.iter().map(|file| vec![0; file.len()]).collect();
    let data_blocks = order.iter().fold(entry_blocks, |next, (file, round)| {
        starts[*file][*round] = next;
        next + runs[*file][*round]
    });
    let fat_count = data_blocks + 1;
    let data_at = (FAT_AT + 8 * fat_count).next_multiple_of(BLOCK_BYTES);
    let entries_at = data_at;
    let mut bytes = vec![0u8; data_at + data_blocks * BLOCK_BYTES];
    let mut buckets = [0u32; BUCKETS as usize];
    for (file, (id, content)) in files.iter().enumerate() {
        let index = file + 1;
        let mut at_in_file = 0;
        for (round, length) in runs[file].iter().enumerate() {
            let (start, first) = (starts[file][round], starts[file][round] + 1);
            let last = first + length - 1;
            let previous = round.checked_sub(1).map_or(FLAG, |before| (starts[file][before] + 1) as u32);
            let next = starts[file].get(round + 1).map_or(0, |after| (after + 1) as u32);
            let extended = if *length > 1 { FLAG } else { 0 };
            put(&mut bytes, FAT_AT + 8 * first, &[previous.to_le_bytes(), (next | extended).to_le_bytes()].concat());
            for tail in first + 1..=last {
                let back = (first as u32 | FLAG).to_le_bytes();
                put(&mut bytes, FAT_AT + 8 * tail, &[back, (last as u32).to_le_bytes()].concat());
            }
            let piece = &content[at_in_file..(at_in_file + length * BLOCK_BYTES).min(content.len())];
            put(&mut bytes, data_at + start * BLOCK_BYTES, piece);
            at_in_file += piece.len();
        }
        let bucket = (key_hash(ROOT, *id) % BUCKETS) as usize;
        let entry = entries_at + index * ENTRY_BYTES;
        put(&mut bytes, entry, &ROOT.to_le_bytes());
        put(&mut bytes, entry + 0x04, &id.to_le_bytes());
        put(&mut bytes, entry + 0x14, &(starts[file][0] as u32).to_le_bytes());
        put(&mut bytes, entry + 0x18, &(content.len() as u64).to_le_bytes());
        put(&mut bytes, entry + 0x28, &std::mem::replace(&mut buckets[bucket], index as u32).to_le_bytes());
    }
    // The empty entry 0 looks like `decoy`'s.
    put(&mut bytes, entries_at, &ROOT.to_le_bytes());
    put(&mut bytes, entries_at + 0x04, &decoy.to_le_bytes());
    put(&mut bytes, 0, b"BDRI");
    put(&mut bytes, 0x04, &0x30000u32.to_le_bytes());
    put(&mut bytes, 0x24, &(BLOCK_BYTES as u32).to_le_bytes());
    put(&mut bytes, 0x38, &(BUCKETS_AT as u64).to_le_bytes());
    put(&mut bytes, 0x40, &BUCKETS.to_le_bytes());
    put(&mut bytes, BUCKETS_AT, &buckets.iter().flat_map(|first| first.to_le_bytes()).collect::<Vec<_>>());
    put(&mut bytes, 0x48, &(FAT_AT as u64).to_le_bytes());
    put(&mut bytes, 0x50, &(fat_count as u32).to_le_bytes());
    put(&mut bytes, 0x58, &(data_at as u64).to_le_bytes());
    put(&mut bytes, 0x60, &(data_blocks as u32).to_le_bytes());
    put(&mut bytes, 0x7C, &(entry_blocks as u32).to_le_bytes());
    put(&mut bytes, 0x80, &(files.len() as u32 + 1).to_le_bytes());
    Bdri { bytes, entries_at }
}

/// Level 3's copy for `block`: a mix of both.
fn chosen_copy(block: usize) -> bool {
    block % 3 == 1 || block % 7 == 0
}

/// A DIFF file of `data`, blocks in their chosen copies.
fn diff(data: &[u8]) -> Vec<u8> {
    let mut level3 = vec![0x11; DATA_IN_LEVEL3];
    level3.extend_from_slice(data);
    level3.resize(level3.len().next_multiple_of(BLOCK_BYTES), 0);
    let blocks = level3.len() / BLOCK_BYTES;
    let level2_bytes = blocks.div_ceil(32) * 4;
    let level2_blocks = level2_bytes >> LEVEL2_SHIFT;
    let level1_bytes = level2_blocks.div_ceil(32) * 4;
    let (level2_at, level3_at) =
        (2 * level1_bytes, (2 * level1_bytes + 2 * level2_bytes).next_multiple_of(BLOCK_BYTES));
    let mut file = vec![FILLER; PARTITION + level3_at + 2 * level3.len()];
    let partition = &mut file[PARTITION..];
    for block in 0..level2_blocks {
        // Level 1 copy 1 is active; copy 0 is opposite.
        set_bit(&mut partition[level1_bytes..], block, block % 2 == 1);
        set_bit(partition, block, block % 2 == 0);
    }
    for (block, content) in level3.chunks(BLOCK_BYTES).enumerate() {
        let active = (block / 32) % 2;
        set_bit(&mut partition[level2_at + active * level2_bytes..], block, chosen_copy(block));
        set_bit(&mut partition[level2_at + (1 - active) * level2_bytes..], block, !chosen_copy(block));
        put(partition, level3_at + usize::from(chosen_copy(block)) * level3.len() + block * BLOCK_BYTES, content);
    }
    file[..PRIMARY_TABLE].fill(0);
    put(&mut file, 0x100, b"DIFF");
    put(&mut file, 0x108, &(SECONDARY_TABLE as u64).to_le_bytes());
    put(&mut file, 0x110, &(PRIMARY_TABLE as u64).to_le_bytes());
    put(&mut file, 0x120, &(PARTITION as u64).to_le_bytes());
    put(&mut file, 0x130, &1u32.to_le_bytes());
    let (ivfc, dpfs) = (SECONDARY_TABLE + 0x44, SECONDARY_TABLE + 0xBC);
    file[SECONDARY_TABLE..PARTITION].fill(0);
    put(&mut file, SECONDARY_TABLE, b"DIFI");
    put(&mut file, SECONDARY_TABLE + 0x08, &0x44u64.to_le_bytes());
    put(&mut file, SECONDARY_TABLE + 0x18, &0xBCu64.to_le_bytes());
    put(&mut file, SECONDARY_TABLE + 0x39, &[1]);
    put(&mut file, ivfc, b"IVFC");
    put(&mut file, ivfc + 0x58, &[(DATA_IN_LEVEL3 as u64).to_le_bytes(), (data.len() as u64).to_le_bytes()].concat());
    put(&mut file, dpfs, b"DPFS");
    let levels =
        [(0, level1_bytes, 1), (level2_at, level2_bytes, LEVEL2_SHIFT), (level3_at, level3.len(), BLOCK_SHIFT)];
    for (index, (at, bytes, shift)) in levels.into_iter().enumerate() {
        let field = dpfs + 0x08 + index * 0x18;
        put(&mut file, field, &[(at as u64).to_le_bytes(), (bytes as u64).to_le_bytes()].concat());
        put(&mut file, field + 0x10, &shift.to_le_bytes());
    }
    file
}

/// The database of `files` as the console stores it.
fn database(files: &[(u64, Vec<u8>)], decoy: u64) -> Vec<u8> {
    diff(&[&b"TICK"[..], &[0; 12], &bdri(files, decoy).bytes].concat())
}

/// Tickets: base, update and DLC, the DLC's second large.
fn shop() -> Vec<(u64, Vec<u8>)> {
    let [base, update, item, large] = shop_tickets();
    vec![(HUNTERS, list(&[&base])), (HUNTERS_UPDATE, list(&[&update])), (HUNTERS_DLC, list(&[&item, &large]))]
}

fn shop_tickets() -> [Vec<u8>; 4] {
    [
        ticket(HUNTERS, 1, 0xAC),
        ticket(HUNTERS_UPDATE, 2, 0xAC),
        ticket(HUNTERS_DLC, 3, 0x30),
        ticket(HUNTERS_DLC, 4, 0x1F00),
    ]
}

/// A title outside the bucket HUNTERS's parts share.
fn decoy() -> u64 {
    (1..0x100)
        .map(|n| HUNTERS + n)
        .find(|id| key_hash(ROOT, *id) % BUCKETS != key_hash(ROOT, HUNTERS) % BUCKETS)
        .unwrap()
}

fn open(bytes: &[u8], probe: &Arc<Probe>) -> io::Result<TicketDb> {
    TicketDb::open(image(bytes, probe))
}

#[test]
fn the_bucket_hash_of_each_known_title_id_equals_its_fixed_value() {
    for (id, hash) in [(HUNTERS, 0x424BBB4F), (HUNTERS_DLC, 0x424BBBC3), (HUNTERS_UPDATE, 0x424BBB41), (0, 0x42468ACF)]
    {
        assert_eq!(key_hash(ROOT, id), hash, "{id:016X}");
    }
}

#[test]
fn every_ticket_reads_whole_and_unchanged() {
    let mut db = open(&database(&shop(), decoy()), &Arc::default()).unwrap();
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    for (expected, (title, id)) in
        shop_tickets().iter().zip([(HUNTERS, 1), (HUNTERS_UPDATE, 2), (HUNTERS_DLC, 3), (HUNTERS_DLC, 4)])
    {
        let read = db.ticket(title, id, &mut buffer).unwrap();
        let alone = (title != HUNTERS_DLC).then_some(expected.len() as u64);
        assert_eq!((&*read.bytes, read.listed), (&expected[..], alone), "{title:016X} {id}");
        assert_eq!((title_of(read.bytes), RawTicket::parse(read.bytes).map(|raw| raw.id)), (Some(title), Some(id)));
    }
}

#[test]
fn a_missing_title_or_ticket_is_not_found() {
    let decoy = decoy();
    let mut db = open(&database(&shop(), decoy), &Arc::default()).unwrap();
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    // An empty bucket, others' bucket, a title's other ticket.
    for (title, id) in [(decoy, 1), (OTHER, 1), (HUNTERS, 2), (HUNTERS_DLC, 1)] {
        assert_eq!(db.ticket(title, id, &mut buffer).unwrap_err().kind(), io::ErrorKind::NotFound, "{title:016X}");
    }
}

#[test]
fn a_ticket_larger_than_the_buffer_is_refused_untouched() {
    let mut db = open(&database(&shop(), decoy()), &Arc::default()).unwrap();
    let mut buffer = vec![0u8; 0x400];
    assert_eq!(db.ticket(HUNTERS_DLC, 4, &mut buffer).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
    assert!(buffer.iter().all(|byte| *byte == 0));
    assert!(db.ticket(HUNTERS_DLC, 3, &mut buffer).is_ok());
}

#[test]
fn a_failed_read_leaves_no_ticket_bytes() {
    let bytes = database(&shop(), decoy());
    let counting = Arc::new(Probe::default());
    let mut db = open(&bytes, &counting).unwrap();
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    db.ticket(HUNTERS_DLC, 4, &mut buffer).unwrap();
    // The last read ends the ticket's own bytes.
    let failing = Arc::new(Probe { failing: Some(counting.reads.load(Ordering::Relaxed) - 1), ..Probe::default() });
    let mut db = open(&bytes, &failing).unwrap();
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    assert_eq!(db.ticket(HUNTERS_DLC, 4, &mut buffer).unwrap_err().to_string(), "worn out");
    assert!(buffer.iter().all(|byte| *byte == 0));
}

#[test]
fn a_lookup_reads_only_the_pieces_it_needs() {
    let mut files = shop();
    files.push((OTHER, vec![0x33; 0x40000]));
    let bytes = database(&files, decoy());
    let probe = Arc::new(Probe::default());
    let mut db = open(&bytes, &probe).unwrap();
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    assert!(db.ticket(HUNTERS_DLC, 4, &mut buffer).is_ok() && db.ticket(HUNTERS, 1, &mut buffer).is_ok());
    let read = probe.bytes.load(Ordering::Relaxed);
    assert!(read < 4 * TICKET_BYTES_MAX as u64, "{read} of {} bytes", bytes.len());
}

#[test]
fn the_container_reads_its_active_copies() {
    let data: Vec<u8> = (0..0x1234u32).map(|n| (n * 31 + n / 7) as u8).collect();
    let mut inner = Diff::open(image(&diff(&data), &Arc::default())).unwrap();
    assert_eq!(inner.size(), data.len() as u64);
    for (at, length) in [(0, data.len()), (1, 0x7F), (0x7F, 2), (0x3E5, 0x801), (0x1200, 0x34)] {
        let mut read = vec![0u8; length];
        read_exact_at(&mut inner, at as u64, &mut read).unwrap();
        assert_eq!(read, data[at..at + length], "{at:X}+{length:X}");
    }
    let mut past = [0u8; 0x40];
    assert_eq!(inner.read_at(0x1220, &mut past).unwrap(), 0x14);
    assert_eq!(inner.read_at(0x2000, &mut past).unwrap(), 0);
}

#[test]
fn damaged_or_foreign_files_are_refused() {
    let good = database(&shop(), decoy());
    let changed = |at: usize, value: &[u8]| {
        let mut bytes = good.clone();
        put(&mut bytes, at, value);
        open(&bytes, &Arc::default()).err().map(|error| Fault::of_io(&error))
    };
    let damaged = |part: Part| Some(Fault::of_io(&unreadable(part)));
    assert_eq!(changed(0x100, b"DIFX"), damaged(Part::Diff));
    // The primary table is not the active one.
    assert_eq!(changed(0x130, &0u32.to_le_bytes()), damaged(Part::Diff));
    assert_eq!(changed(SECONDARY_TABLE + 0x38, &[1]), damaged(Part::External));
    let truncated = &good[..good.len() / 2];
    assert_eq!(open(truncated, &Arc::default()).err().map(|error| Fault::of_io(&error)), damaged(Part::Diff));
    let files = bdri(&shop(), decoy()).bytes;
    let wrapped = |magic: &[u8], files: &[u8]| {
        open(&diff(&[magic, &[0; 12], files].concat()), &Arc::default()).err().map(|error| Fault::of_io(&error))
    };
    assert_eq!(wrapped(b"TICX", &files), damaged(Part::Header));
    assert_eq!(wrapped(MAGIC, &[b"BDRX", &files[4..]].concat()), damaged(Part::Bdri));
    assert!(wrapped(MAGIC, &files).is_none());
    let fault = damaged(Part::Bdri).unwrap();
    assert_eq!((fault.failure, fault.detail.as_deref()), (Failure::TicketDbUnreadable, Some("Bdri")));
}

#[test]
fn a_looping_bucket_ends_as_damaged() {
    let inner = bdri(&shop(), decoy());
    let mut bytes = inner.bytes;
    // Bucket chain 3, 2, 1; now 2 leads to 3.
    put(&mut bytes, inner.entries_at + 2 * ENTRY_BYTES + 0x28, &3u32.to_le_bytes());
    let mut files = InnerFat::open(Image { bytes: Arc::new(bytes), probe: Arc::default() }, 0).unwrap();
    assert!(files.find(HUNTERS_DLC).is_ok());
    assert_eq!(Fault::of_io(&files.find(HUNTERS).unwrap_err()), Fault::of_io(&unreadable(Part::Bdri)));
}

#[test]
fn tickets_in_equal_slots_read_too() {
    // The header's length is one slot each.
    let (item, other) = (ticket(HUNTERS_DLC, 3, 0x30), ticket(HUNTERS_DLC, 4, 0x80));
    let slot = item.len().max(other.len());
    let padded = |ticket: &[u8]| [ticket, &vec![0; slot - ticket.len()]].concat();
    let header = [2u32.to_le_bytes(), (slot as u32).to_le_bytes()].concat();
    let slots = [header, padded(&item), padded(&other)].concat();
    let mut db = open(&database(&[(HUNTERS_DLC, slots)], decoy()), &Arc::default()).unwrap();
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    assert_eq!(&*db.ticket(HUNTERS_DLC, 4, &mut buffer).unwrap().bytes, &other[..]);
    assert_eq!(&*db.ticket(HUNTERS_DLC, 3, &mut buffer).unwrap().bytes, &item[..]);
}

#[test]
fn a_damaged_list_names_its_part_and_check_and_no_number() {
    let item = ticket(HUNTERS_DLC, 3, 0x30);
    let total = (item.len() + 0x40 + LIST_HEADER_BYTES as usize) as u32;
    let bytes = [&2u32.to_le_bytes()[..], &total.to_le_bytes(), &item, &[0; 0x40]].concat();
    let mut db = open(&database(&[(HUNTERS_DLC, bytes)], decoy()), &Arc::default()).unwrap();
    let error = db.ticket(HUNTERS_DLC, 9, &mut vec![0u8; TICKET_BYTES_MAX]).unwrap_err();
    let detail = Some("List SignatureType".to_string());
    assert_eq!(Fault::of_io(&error), Fault { failure: Failure::TicketDbUnreadable, detail });
}
