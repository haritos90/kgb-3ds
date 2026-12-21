//! Records read back whole, or not at all.

use super::*;

fn record() -> Record {
    Record {
        link: "http://192.168.1.20/dl/app.cia".into(),
        landing: Landing::Install,
        length: 1_000_000,
        validator: Some(Validator::Tag("\"v1\"".into())),
        flushed: 393_216,
        hop: Some([3; HOP_BYTES]),
        is_whole_link: true,
    }
}

fn encoded(record: &Record) -> Vec<u8> {
    record.encode().unwrap_or_else(|| panic!("{record:?} encodes"))
}

/// `bytes` with its checksum made right again.
fn summed(mut bytes: Vec<u8>) -> Vec<u8> {
    let body = bytes.len() - SUM_BYTES;
    let sum = Sha256::digest(&bytes[..body]);
    bytes[body..].copy_from_slice(&sum);
    bytes
}

#[test]
fn a_record_reads_back_as_written() {
    let placed = Record {
        landing: Landing::Place("/3ds/My App.3dsx".into()),
        validator: Some(Validator::Modified(crate::time::http_date(1_764_583_200).to_string())),
        is_whole_link: false,
        ..record()
    };
    let whole = Record { validator: None, flushed: 1_000_000, ..record() };
    for kept in [record(), placed, whole] {
        assert_eq!(Record::decode(&encoded(&kept)), Some(kept));
    }
}

#[test]
fn any_changed_byte_damages_it() {
    let bytes = encoded(&record());
    for at in 0..bytes.len() {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0x40;
        assert_eq!(Record::decode(&damaged), None, "byte {at}");
    }
}

#[test]
fn a_shorter_or_longer_record_is_damaged() {
    let bytes = encoded(&record());
    for cut in 0..bytes.len() {
        assert_eq!(Record::decode(&bytes[..cut]), None, "{cut} bytes");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(Record::decode(&longer), None);
    let mut padded = bytes[..bytes.len() - SUM_BYTES].to_vec();
    padded.extend_from_slice(&[0; SUM_BYTES + 1]);
    assert_eq!(Record::decode(&summed(padded)), None, "a field too many");
}

#[test]
fn an_unknown_version_or_kind_is_not_read() {
    let bytes = encoded(&record());
    // Version, landing, then the validator's kind after two numbers.
    for (at, value) in [(4, VERSION + 1), (4, 0), (5, 2), (22, 3), (22, 2)] {
        let mut changed = bytes.clone();
        changed[at] = value;
        assert_eq!(Record::decode(&summed(changed)), None, "byte {at} = {value}");
    }
    let mut magic = bytes.clone();
    magic[..4].copy_from_slice(b"KGBe");
    assert_eq!(Record::decode(&summed(magic)), None);
}

#[test]
fn fields_out_of_bounds_are_never_written_nor_read() {
    let odd = [
        Record { link: String::new(), ..record() },
        Record { link: format!("http://192.168.1.20/{}", "a".repeat(MOST_LINK_BYTES)), ..record() },
        Record { link: "http://192.168.1.20/a\nb".into(), ..record() },
        Record { length: 0, flushed: 0, ..record() },
        Record { length: FAT_FILE_MAX_BYTES + 1, ..record() },
        Record { flushed: 1_000_001, ..record() },
        Record { validator: Some(Validator::Tag("W/\"v1\"".into())), ..record() },
        Record { validator: Some(Validator::Modified("yesterday".into())), ..record() },
        Record { landing: Landing::Place("3ds/app.3dsx".into()), ..record() },
        Record { landing: Landing::Place("/3ds/../app.3dsx".into()), ..record() },
        Record { landing: Landing::Place(format!("/{}", "a/".repeat(MOST_TARGET_BYTES / 2))), ..record() },
    ];
    for record in odd {
        assert_eq!(record.encode(), None, "{record:?}");
        // Written by hand, the same fields are refused on reading.
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&[VERSION, u8::from(matches!(record.landing, Landing::Place(_)))]);
        bytes.extend_from_slice(&record.length.to_le_bytes());
        bytes.extend_from_slice(&record.flushed.to_le_bytes());
        bytes.push(u8::from(matches!(record.validator, Some(Validator::Modified(_)))));
        put(&mut bytes, record.validator.as_ref().map_or("", Validator::as_str), 1);
        bytes.push(WHOLE_LINK);
        bytes.extend_from_slice(&[3; HOP_BYTES]);
        put(&mut bytes, &record.link, 2);
        put(&mut bytes, if let Landing::Place(path) = &record.landing { path } else { "" }, 2);
        bytes.extend_from_slice(&Sha256::digest(&bytes));
        assert_eq!(Record::decode(&bytes), None, "{record:?}");
    }
}

#[test]
fn an_install_record_naming_a_target_is_damaged() {
    let placed = Record { landing: Landing::Place("/3ds/app.3dsx".into()), ..record() };
    let mut bytes = encoded(&placed);
    // The landing kind follows the magic and the version.
    bytes[5] = 0;
    assert_eq!(Record::decode(&summed(bytes)), None);
}

#[test]
fn the_longest_record_fits_its_bound() {
    let mut path = String::from("/3ds");
    while path.len() < MOST_TARGET_BYTES {
        let name = "b".repeat((MOST_TARGET_BYTES - path.len() - 1).min(200));
        path = format!("{path}/{name}");
    }
    let longest = Record {
        link: format!("http://{}", "a".repeat(MOST_LINK_BYTES - "http://".len())),
        landing: Landing::Place(path),
        validator: Some(Validator::Tag(format!("\"{}\"", "c".repeat(MOST_VALIDATOR_BYTES - 2)))),
        length: FAT_FILE_MAX_BYTES,
        flushed: FAT_FILE_MAX_BYTES,
        hop: Some([3; HOP_BYTES]),
        is_whole_link: false,
    };
    let bytes = encoded(&longest);
    assert!(bytes.len() <= MOST_RECORD_BYTES, "{} bytes", bytes.len());
    assert_eq!(Record::decode(&bytes), Some(longest));
}

/// `record` as the layout before flags and hop wrote it.
pub(in crate::install::link) fn first_layout(record: &Record) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&[FIRST_VERSION, 0]);
    bytes.extend_from_slice(&record.length.to_le_bytes());
    bytes.extend_from_slice(&record.flushed.to_le_bytes());
    bytes.push(0);
    put(&mut bytes, record.validator.as_ref().map_or("", Validator::as_str), 1);
    put(&mut bytes, &record.link, 2);
    put(&mut bytes, "", 2);
    bytes.extend_from_slice(&Sha256::digest(&bytes));
    bytes
}

#[test]
fn an_older_record_knows_no_hop_and_is_never_written_again() {
    let older = Record::decode(&first_layout(&record()));
    assert_eq!(older, Some(Record { hop: None, is_whole_link: false, ..record() }));
    assert_eq!(older.and_then(|older| older.encode()), None);
}

#[test]
fn only_a_whole_part_goes_without_a_validator_and_flags_are_known() {
    assert_eq!(Record { validator: None, ..record() }.encode(), None, "a part not whole");
    let whole = Record { validator: None, flushed: 1_000_000, ..record() };
    let mut bytes = encoded(&whole);
    // Magic to the empty validator's length, then the flags.
    let flags = 4 + 1 + 1 + 8 + 8 + 1 + 1;
    assert_eq!(bytes[flags], WHOLE_LINK);
    bytes[flags] = 2;
    assert_eq!(Record::decode(&summed(bytes)), None, "an unknown flag");
}

#[test]
fn kind_two_requires_current_version_and_empty_validator() {
    let whole = Record { flushed: 1_000_000, ..record() };
    let mut bytes = encoded(&whole);
    bytes[22] = 2;
    assert_eq!(Record::decode(&summed(bytes)), None, "non-empty value for kind 2");
    let mut v1 = first_layout(&Record { validator: None, flushed: 1_000_000, ..record() });
    v1[22] = 2;
    assert_eq!(Record::decode(&summed(v1)), None, "kind 2 unknown in version 1");
}
