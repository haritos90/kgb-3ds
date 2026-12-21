use super::super::setup::validate_setup_packet;
use super::super::*;
use super::{BitWriter, encode_ogg_sine, open, write_ogg_page};
use crate::failure::Failure;
use crate::music::tests::{card, put};
use crate::platform::Fs;

fn wrap_setup_in_ogg(setup: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    let serial = 0x5555_1234;
    let mut ident = b"\x01vorbis\0\0\0\0".to_vec();
    ident.push(1);
    ident.extend_from_slice(&44_100u32.to_le_bytes());
    ident.extend_from_slice(&[0u8; 12]);
    ident.push(0x88);
    ident.push(1);
    write_ogg_page(&mut out, 0x02, 0, serial, 0, &[ident]);
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut out, 0x00, 0, serial, 1, &[comment, setup]);
    out
}

fn write_minimal_codebook(writer: &mut BitWriter, dim: u16, entries: u32, sparse_empty: bool, lookup_type: u8) {
    writer.write_bits(0x56_4342, 24);
    writer.write_bits(u32::from(dim), 16);
    writer.write_bits(entries, 24);
    writer.write_bits(0, 1);
    if sparse_empty {
        writer.write_bits(1, 1);
        for _ in 0..entries {
            writer.write_bits(0, 1);
        }
    } else {
        writer.write_bits(0, 1);
        for _ in 0..entries {
            writer.write_bits(0, 5);
        }
    }
    writer.write_bits(u32::from(lookup_type), 4);
    if lookup_type != 0 {
        writer.write_bits(0, 32);
        writer.write_bits(0, 32);
        writer.write_bits(0, 4);
        writer.write_bits(0, 1);
        let values = if lookup_type == 1 && dim > 1 { 1 } else { entries * u32::from(dim) };
        for _ in 0..values {
            writer.write_bits(0, 1);
        }
    }
}

fn write_tail_mapping_and_mode(writer: &mut BitWriter) {
    writer.write_bits(0, 6);
    writer.write_bits(0, 16);
    writer.write_bits(0, 1);
    writer.write_bits(0, 1);
    writer.write_bits(0, 2);
    writer.write_bits(0, 8);
    writer.write_bits(0, 8);
    writer.write_bits(0, 8);
    writer.write_bits(0, 6);
    writer.write_bits(0, 1);
    writer.write_bits(0, 16);
    writer.write_bits(0, 16);
    writer.write_bits(0, 8);
    writer.write_bits(1, 1);
}

fn write_tail_residue_mapping_mode(writer: &mut BitWriter, classbook: u32) {
    writer.write_bits(0, 6);
    writer.write_bits(1, 16);
    writer.write_bits(0, 24);
    writer.write_bits(128, 24);
    writer.write_bits(15, 24);
    writer.write_bits(0, 6);
    writer.write_bits(classbook, 8);
    writer.write_bits(0, 3);
    writer.write_bits(0, 1);
    write_tail_mapping_and_mode(writer);
}

fn write_tail_time_floor_residue_mapping_mode(writer: &mut BitWriter, classbook: u32) {
    writer.write_bits(0, 6);
    writer.write_bits(0, 16);
    writer.write_bits(0, 6);
    writer.write_bits(1, 16);
    writer.write_bits(0, 5);
    writer.write_bits(0, 2);
    writer.write_bits(4, 4);
    write_tail_residue_mapping_mode(writer, classbook);
}

fn assert_setup_rejected(name: &str, setup: Vec<u8>) {
    assert!(validate_setup_packet(&setup, 1).is_err(), "{name} should fail validation");
    let ogg = wrap_setup_in_ogg(setup);
    let cause = Failure::carried(&open(name, &ogg).1.unwrap_err());
    assert_eq!(cause, Some(Failure::SongDamaged), "{name} should map to SongDamaged");
}

#[test]
fn rejects_vq_dim_zero_oom_and_oversized_codebooks() {
    // lookup_type 1 with dim 0 triggers huge alloc.
    let mut vq_oom = BitWriter::new();
    vq_oom.write_bytes(b"\x05vorbis");
    vq_oom.write_bits(1, 8);
    vq_oom.write_bits(0x56_4342, 24);
    vq_oom.write_bits(0, 16);
    vq_oom.write_bits(1, 24);
    vq_oom.write_bits(0, 1);
    vq_oom.write_bits(0, 1);
    vq_oom.write_bits(0, 5);
    vq_oom.write_bits(1, 4);
    vq_oom.write_bits(0, 32);
    vq_oom.write_bits(0, 32);
    vq_oom.write_bits(0, 4);
    vq_oom.write_bits(0, 1);
    vq_oom.write_bits(0, 1);
    write_minimal_codebook(&mut vq_oom, 1, 1, false, 0);
    write_tail_time_floor_residue_mapping_mode(&mut vq_oom, 1);
    assert_setup_rejected("ogg-vq-dim0", vq_oom.finish());

    // Entries past 3DS RAM cap fail before allocation.
    let mut huge_entries = BitWriter::new();
    huge_entries.write_bytes(b"\x05vorbis");
    huge_entries.write_bits(0, 8);
    huge_entries.write_bits(0x56_4342, 24);
    huge_entries.write_bits(1, 16);
    huge_entries.write_bits(100_000, 24);
    huge_entries.write_bits(1, 1);
    huge_entries.write_bits(0, 5);
    huge_entries.write_bits(100_000, 17);
    huge_entries.write_bits(0, 4);
    write_tail_time_floor_residue_mapping_mode(&mut huge_entries, 0);
    assert_setup_rejected("ogg-huge-entries", huge_entries.finish());
}

#[test]
fn rejects_ordered_codebook_lengths_over_32_and_allows_valid_skip() {
    // Ordered codebook exceeding length 32 fails.
    let mut over_32 = BitWriter::new();
    over_32.write_bytes(b"\x05vorbis");
    over_32.write_bits(0, 8);
    over_32.write_bits(0x56_4342, 24);
    over_32.write_bits(1, 16);
    over_32.write_bits(2, 24);
    over_32.write_bits(1, 1);
    over_32.write_bits(31, 5);
    over_32.write_bits(1, 2);
    over_32.write_bits(1, 1);
    over_32.write_bits(0, 4);
    write_tail_time_floor_residue_mapping_mode(&mut over_32, 0);
    assert_setup_rejected("ogg-ordered-33", over_32.finish());

    // Repeated zero counts cannot wrap current_length past 32.
    let mut zero_loop = BitWriter::new();
    zero_loop.write_bytes(b"\x05vorbis");
    zero_loop.write_bits(0, 8);
    zero_loop.write_bits(0x56_4342, 24);
    zero_loop.write_bits(1, 16);
    zero_loop.write_bits(2, 24);
    zero_loop.write_bits(1, 1);
    zero_loop.write_bits(0, 5);
    for _ in 0..32 {
        zero_loop.write_bits(0, 2);
    }
    zero_loop.write_bits(2, 2);
    zero_loop.write_bits(0, 4);
    write_tail_time_floor_residue_mapping_mode(&mut zero_loop, 0);
    assert_setup_rejected("ogg-ordered-zeros", zero_loop.finish());

    // Valid ordered codebook skipping length 3 passes.
    let mut valid = BitWriter::new();
    valid.write_bytes(b"\x05vorbis");
    valid.write_bits(0, 8);
    valid.write_bits(0x56_4342, 24);
    valid.write_bits(1, 16);
    valid.write_bits(6, 24);
    valid.write_bits(1, 1);
    valid.write_bits(0, 5);
    valid.write_bits(1, 3);
    valid.write_bits(1, 3);
    valid.write_bits(0, 3);
    valid.write_bits(4, 3);
    valid.write_bits(0, 4);
    valid.write_bits(0, 6);
    valid.write_bits(0, 16);
    valid.write_bits(0, 6);
    valid.write_bits(1, 16);
    valid.write_bits(0, 5);
    valid.write_bits(0, 2);
    valid.write_bits(4, 4);
    valid.write_bits(0, 6);
    valid.write_bits(1, 16);
    valid.write_bits(0, 24);
    valid.write_bits(128, 24);
    valid.write_bits(15, 24);
    valid.write_bits(0, 6);
    valid.write_bits(0, 8);
    valid.write_bits(0, 3);
    valid.write_bits(0, 1);
    write_tail_mapping_and_mode(&mut valid);
    let packet = valid.finish();
    validate_setup_packet(&packet, 1).unwrap();
    read_header_setup(&packet, 1, (8, 8)).unwrap();
}

#[test]
fn rejects_empty_huffman_trees_bad_floor0_and_bad_residue() {
    // Floor1 referencing an empty sparse Huffman tree.
    let mut empty_floor1 = BitWriter::new();
    empty_floor1.write_bytes(b"\x05vorbis");
    empty_floor1.write_bits(1, 8);
    write_minimal_codebook(&mut empty_floor1, 1, 1, false, 0);
    write_minimal_codebook(&mut empty_floor1, 1, 2, true, 0);
    empty_floor1.write_bits(0, 6);
    empty_floor1.write_bits(0, 16);
    empty_floor1.write_bits(0, 6);
    empty_floor1.write_bits(1, 16);
    empty_floor1.write_bits(1, 5);
    empty_floor1.write_bits(0, 4);
    empty_floor1.write_bits(0, 3);
    empty_floor1.write_bits(0, 2);
    empty_floor1.write_bits(2, 8);
    empty_floor1.write_bits(0, 2);
    empty_floor1.write_bits(4, 4);
    empty_floor1.write_bits(1, 4);
    write_tail_residue_mapping_mode(&mut empty_floor1, 0);
    assert_setup_rejected("ogg-empty-floor1", empty_floor1.finish());

    // Bad floor0 order, amplitude bits, and book index.
    for &(label, order, rate, bark, amp_bits, book) in &[
        ("ogg-floor0-order1", 1u32, 44_100u32, 128u32, 8u32, 0u32),
        ("ogg-floor0-rate0", 4, 0, 128, 8, 0),
        ("ogg-floor0-bark0", 4, 44_100, 0, 8, 0),
        ("ogg-floor0-amp32", 4, 44_100, 128, 32, 0),
        ("ogg-floor0-amp31", 4, 44_100, 128, 31, 0),
        ("ogg-floor0-book-oob", 4, 44_100, 128, 8, 1),
    ] {
        let mut bw = BitWriter::new();
        bw.write_bytes(b"\x05vorbis");
        bw.write_bits(0, 8);
        write_minimal_codebook(&mut bw, 1, 1, false, 1);
        bw.write_bits(0, 6);
        bw.write_bits(0, 16);
        bw.write_bits(0, 6);
        bw.write_bits(0, 16);
        bw.write_bits(order, 8);
        bw.write_bits(rate, 16);
        bw.write_bits(bark, 16);
        bw.write_bits(amp_bits, 6);
        bw.write_bits(90, 8);
        bw.write_bits(0, 4);
        bw.write_bits(book, 8);
        write_tail_residue_mapping_mode(&mut bw, 0);
        assert_setup_rejected(label, bw.finish());
    }

    // Floor0 referencing an empty sparse Huffman tree.
    let mut empty_floor0 = BitWriter::new();
    empty_floor0.write_bytes(b"\x05vorbis");
    empty_floor0.write_bits(1, 8);
    write_minimal_codebook(&mut empty_floor0, 1, 1, false, 0);
    write_minimal_codebook(&mut empty_floor0, 1, 2, true, 1);
    empty_floor0.write_bits(0, 6);
    empty_floor0.write_bits(0, 16);
    empty_floor0.write_bits(0, 6);
    empty_floor0.write_bits(0, 16);
    empty_floor0.write_bits(4, 8);
    empty_floor0.write_bits(44_100, 16);
    empty_floor0.write_bits(128, 16);
    empty_floor0.write_bits(8, 6);
    empty_floor0.write_bits(90, 8);
    empty_floor0.write_bits(0, 4);
    empty_floor0.write_bits(1, 8);
    write_tail_residue_mapping_mode(&mut empty_floor0, 0);
    assert_setup_rejected("ogg-empty-floor0", empty_floor0.finish());
}

#[test]
fn rejects_bad_residue_bit7_and_dim_zero() {
    // Residue cascade bit 7 with lookup_type 0 book.
    let mut res_bit7 = BitWriter::new();
    res_bit7.write_bytes(b"\x05vorbis");
    res_bit7.write_bits(0, 8);
    write_minimal_codebook(&mut res_bit7, 1, 1, false, 0);
    res_bit7.write_bits(0, 6);
    res_bit7.write_bits(0, 16);
    res_bit7.write_bits(0, 6);
    res_bit7.write_bits(1, 16);
    res_bit7.write_bits(0, 5);
    res_bit7.write_bits(0, 2);
    res_bit7.write_bits(4, 4);
    res_bit7.write_bits(0, 6);
    res_bit7.write_bits(1, 16);
    res_bit7.write_bits(0, 24);
    res_bit7.write_bits(128, 24);
    res_bit7.write_bits(15, 24);
    res_bit7.write_bits(0, 6);
    res_bit7.write_bits(0, 8);
    res_bit7.write_bits(0, 3);
    res_bit7.write_bits(1, 1);
    res_bit7.write_bits(0x10, 5);
    write_tail_mapping_and_mode(&mut res_bit7);
    assert_setup_rejected("ogg-residue-bit7", res_bit7.finish());

    // Residue classbook with dimensions 0 rejected.
    let mut res_dim0 = BitWriter::new();
    res_dim0.write_bytes(b"\x05vorbis");
    res_dim0.write_bits(0, 8);
    write_minimal_codebook(&mut res_dim0, 0, 1, false, 0);
    res_dim0.write_bits(0, 6);
    res_dim0.write_bits(0, 16);
    res_dim0.write_bits(0, 6);
    res_dim0.write_bits(1, 16);
    res_dim0.write_bits(0, 5);
    res_dim0.write_bits(0, 2);
    res_dim0.write_bits(4, 4);
    res_dim0.write_bits(0, 6);
    res_dim0.write_bits(0, 16);
    res_dim0.write_bits(0, 24);
    res_dim0.write_bits(128, 24);
    res_dim0.write_bits(15, 24);
    res_dim0.write_bits(0, 6);
    res_dim0.write_bits(0, 8);
    res_dim0.write_bits(0, 3);
    res_dim0.write_bits(0, 1);
    write_tail_mapping_and_mode(&mut res_dim0);
    assert_setup_rejected("ogg-residue-dim0", res_dim0.finish());

    // Residue pass book referencing an empty Huffman tree.
    let mut res_empty = BitWriter::new();
    res_empty.write_bytes(b"\x05vorbis");
    res_empty.write_bits(1, 8);
    write_minimal_codebook(&mut res_empty, 1, 1, false, 0);
    write_minimal_codebook(&mut res_empty, 1, 2, true, 1);
    res_empty.write_bits(0, 6);
    res_empty.write_bits(0, 16);
    res_empty.write_bits(0, 6);
    res_empty.write_bits(1, 16);
    res_empty.write_bits(0, 5);
    res_empty.write_bits(0, 2);
    res_empty.write_bits(4, 4);
    res_empty.write_bits(0, 6);
    res_empty.write_bits(1, 16);
    res_empty.write_bits(0, 24);
    res_empty.write_bits(128, 24);
    res_empty.write_bits(15, 24);
    res_empty.write_bits(0, 6);
    res_empty.write_bits(0, 8);
    res_empty.write_bits(1, 3);
    res_empty.write_bits(0, 1);
    res_empty.write_bits(1, 8);
    write_tail_mapping_and_mode(&mut res_empty);
    assert_setup_rejected("ogg-residue-empty", res_empty.finish());
}

#[test]
fn ident_packet_requires_exact_framing_byte_one() {
    let mut valid = encode_ogg_sine(44_100, 1, &[440.0], 2048, 64_000, &[]);
    // Framing byte is the last byte of ident.
    let framing_at = 27 + 1 + 29;
    assert_eq!(valid[framing_at], 1);
    valid[framing_at] = 3;
    // Recompute BOS CRC so only framing fails.
    let page_end = 27 + 1 + 30;
    valid[22..26].fill(0);
    let crc = page::ogg_crc(0, &valid[..page_end]);
    valid[22..26].copy_from_slice(&crc.to_le_bytes());

    let fs = card("ogg-framing-3");
    put(&fs, "/song.ogg", &valid);
    let probed_err = probe(fs.open("/song.ogg").unwrap().as_mut()).unwrap_err();
    assert_eq!(Failure::carried(&probed_err), Some(Failure::SongDamaged));
    let opened_err = Ogg::new().open(fs.open("/song.ogg").unwrap()).unwrap_err();
    assert_eq!(Failure::carried(&opened_err), Some(Failure::SongDamaged));
}
