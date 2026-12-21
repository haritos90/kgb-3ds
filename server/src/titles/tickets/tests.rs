use super::*;

const HUNTERS: u64 = 0x0004_0000_0012_6300;
const HUNTERS_DLC: u64 = 0x0004_008C_0012_6300;
const TICKET_ID: u64 = 0x0004_A1B2_C3D4_E5F6;
const CONSOLE_ID: u32 = 0x0A1B_2C3D;
const ACCOUNT: u32 = 0x1A2B_3C4D;
/// Version 1.1.0.
const VERSION: u16 = 0x0410;
const TITLE_KEY_AT: usize = 0x7F;
const TITLE_KEY_BYTES: usize = 16;
/// Ticket data after the signature, content index included.
const DATA_BYTES: usize = 0x210;
/// Each signature type with its block's length.
const SIGNATURES: [(u32, usize); 6] =
    [(0x10000, 0x240), (0x10001, 0x140), (0x10002, 0x80), (0x10003, 0x240), (0x10004, 0x140), (0x10005, 0x80)];

fn ticket(title: u64, id: u64) -> Ticket {
    Ticket {
        title,
        id,
        version: 0,
        size: 848,
        launch_limit: None,
        covers: Covers::All,
        raw: None,
        console: Tie::Unknown,
        is_stored: false,
    }
}

/// A shop ticket for HUNTERS, signed by `kind`.
fn exported(kind: u32, signature: usize, issuer: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; signature + DATA_BYTES];
    bytes[..4].copy_from_slice(&kind.to_be_bytes());
    let data = &mut bytes[signature..];
    let mut put = |at: usize, field: &[u8]| data[at..at + field.len()].copy_from_slice(field);
    put(ISSUER_AT, issuer);
    put(TITLE_KEY_AT, &[0xA5; TITLE_KEY_BYTES]);
    put(TICKET_ID_AT, &TICKET_ID.to_be_bytes());
    put(CONSOLE_ID_AT, &CONSOLE_ID.to_be_bytes());
    put(TITLE_ID_AT, &HUNTERS.to_be_bytes());
    put(VERSION_AT, &VERSION.to_be_bytes());
    put(ACCOUNT_AT, &ACCOUNT.to_be_bytes());
    bytes
}

fn shop(kind: u32, signature: usize) -> Vec<u8> {
    exported(kind, signature, RETAIL_ISSUER)
}

#[test]
fn every_signature_type_reads_the_same_fields() {
    let expected = RawTicket {
        issuer: Issuer::Retail,
        id: TICKET_ID,
        console: CONSOLE_ID,
        title: HUNTERS,
        version: VERSION,
        account: ACCOUNT,
    };
    for (kind, signature) in SIGNATURES {
        assert_eq!(RawTicket::parse(&shop(kind, signature)), Some(expected), "{kind:X}");
        assert_eq!(title_of(&shop(kind, signature)[..signature + TITLE_ID_AT + 8]), Some(HUNTERS), "{kind:X}");
    }
    assert_eq!(title_of(&[0, 1, 0, 4]), None);
}

#[test]
fn a_ticket_takes_the_fixed_id_in_every_signature_type() {
    for (kind, signature) in SIGNATURES {
        let mut bytes = shop(kind, signature);
        assert_eq!(set_id(&mut bytes, APP_TICKET_ID), Some(()), "{kind:X}");
        assert_eq!(RawTicket::parse(&bytes).map(|raw| (raw.id, raw.title)), Some((APP_TICKET_ID, HUNTERS)), "{kind:X}");
        let mut cut = shop(kind, signature);
        cut.truncate(signature + TICKET_ID_AT + 7);
        assert_eq!(set_id(&mut cut, APP_TICKET_ID), None, "{kind:X}");
    }
    assert_eq!(set_id(&mut [0, 1, 0, 4], APP_TICKET_ID), None);
}

#[test]
fn old_tickets_go_only_beside_the_fixed_one() {
    let (fixed, old, older) = (APP_TICKET_ID, 0x0004_EA1A_9D7A_4183, 0x0004_33BE_6B9B_C58D);
    assert_eq!(stale(&[old, fixed, older], fixed), [old, older]);
    assert_eq!(stale(&[fixed], fixed), Vec::<u64>::new());
    // Without the fixed ticket, nothing is deleted.
    assert_eq!(stale(&[old, older], fixed), Vec::<u64>::new());
    assert_eq!(stale(&[], fixed), Vec::<u64>::new());
}

#[test]
fn a_short_or_unknown_ticket_reads_nothing() {
    for (kind, signature) in SIGNATURES {
        let bytes = shop(kind, signature);
        let end = signature + ACCOUNT_AT + 4;
        assert!(RawTicket::parse(&bytes[..end]).is_some(), "{kind:X}");
        assert_eq!(RawTicket::parse(&bytes[..end - 1]), None, "{kind:X}");
    }
    assert_eq!(RawTicket::parse(&[]), None);
    assert_eq!(RawTicket::parse(&[0, 1, 0]), None);
    for kind in [0x10006, 0x0, 0x20000, 0xFFFF_FFFF] {
        assert_eq!(RawTicket::parse(&exported(kind, 0x140, RETAIL_ISSUER)), None, "{kind:X}");
    }
}

#[test]
fn only_the_shop_issuer_is_retail() {
    let issuer = |name: &[u8]| RawTicket::parse(&exported(0x10004, 0x140, name)).map(|raw| raw.issuer);
    assert_eq!(issuer(b"Root-CA00000003-XS0000000c"), Some(Issuer::Retail));
    for other in [&b"Root-CA00000004-XS00000009"[..], b"Root-CA00000003-XS0000000cX", b"", b"Root"] {
        assert_eq!(issuer(other), Some(Issuer::Other), "{}", String::from_utf8_lossy(other));
    }
}

#[test]
fn the_title_key_never_reaches_the_result() {
    let mut keyed = shop(0x10004, 0x140);
    let plain = RawTicket::parse(&keyed);
    keyed[0x140 + TITLE_KEY_AT..][..TITLE_KEY_BYTES].fill(0x5A);
    assert_eq!(RawTicket::parse(&keyed), plain);
}

#[test]
fn the_console_id_is_compared_with_this_one() {
    assert_eq!(Tie::of(Some(0), Some(CONSOLE_ID)), Tie::Unrestricted);
    assert_eq!(Tie::of(Some(0), None), Tie::Unrestricted);
    assert_eq!(Tie::of(Some(CONSOLE_ID), Some(CONSOLE_ID)), Tie::Matches);
    assert_eq!(Tie::of(Some(CONSOLE_ID), Some(0x7B2C_3D4E)), Tie::NoMatch);
    assert_eq!(Tie::of(Some(CONSOLE_ID), None), Tie::Unknown);
    assert_eq!(Tie::of(None, Some(CONSOLE_ID)), Tie::Unknown);
}

#[test]
fn an_export_fills_in_its_own_ticket_only() {
    let bytes = shop(0x10004, 0x140);
    let full = ticket(HUNTERS, TICKET_ID).with_export(&bytes, Some(CONSOLE_ID));
    assert_eq!(full.raw.map(|raw| raw.account), Some(ACCOUNT));
    assert_eq!((full.version, full.console), (VERSION, Tie::Matches));
    assert_eq!(ticket(HUNTERS, TICKET_ID).with_export(&bytes, Some(1)).console, Tie::NoMatch);
    // Another ticket's bytes, or none, leave the summary.
    for refused in
        [ticket(HUNTERS, 7).with_export(&bytes, Some(CONSOLE_ID)), ticket(HUNTERS, TICKET_ID).with_export(&[], None)]
    {
        assert_eq!((refused.raw, refused.console, refused.version), (None, Tie::Unknown, 0));
    }
    assert!(ticket(HUNTERS, TICKET_ID).read_from(&bytes, None).is_ok());
    let unread = |export: &[u8]| ticket(HUNTERS, 7).read_from(export, None).unwrap_err().detail;
    assert_eq!(unread(&bytes).as_deref(), Some("Identity"));
    assert_eq!(unread(&bytes[..0x40]).as_deref(), Some("Length"));
    assert_eq!(unread(&[0xFF; 0x40]).as_deref(), Some("SignatureType"));
}

#[test]
fn dlc_counts_its_owned_items_and_others_cover_all() {
    let contents = [(0, true), (1, true), (2, false), (3, true)];
    let items = contents.iter().fold(OwnedItems::default(), |sum, (index, is_owned)| sum.count(*index, *is_owned));
    assert_eq!(items, OwnedItems { owned: 2, total: 3 });
    assert_eq!(Covers::of(HUNTERS_DLC, || Some(items)), Covers::Items(items));
    assert_eq!(Covers::of(HUNTERS_DLC, || None), Covers::Unknown);
    for whole in [HUNTERS, 0x0004_000E_0012_6300, 0x0004_0010_0002_2800] {
        assert_eq!(Covers::of(whole, || panic!("not asked for {whole:X}")), Covers::All);
    }
}

#[test]
fn a_game_or_system_app_looks_for_its_update_and_dlc_tickets() {
    assert_eq!(family_titles(HUNTERS), [HUNTERS, 0x0004_000E_0012_6300, HUNTERS_DLC]);
    let plaza = 0x0004_0010_0002_2800;
    assert_eq!(family_titles(plaza), [plaza, 0x0004_000E_0002_2800, 0x0004_008C_0002_2800]);
    // Demos, DSiWare and others have only their own.
    for alone in [0x0004_0002_0012_6300, 0x0004_8004_484E_4741, 0x0004_0030_0000_8F02] {
        assert_eq!(family_titles(alone), [alone]);
    }
}

#[test]
fn tickets_group_by_part_then_id() {
    let dlc = ticket(HUNTERS_DLC, 3);
    let update = ticket(0x0004_000E_0012_6300, 9);
    let (old, new) = (ticket(HUNTERS, 7), ticket(HUNTERS, 2));
    let found = grouped(vec![dlc, update, old, new, dlc]);
    assert_eq!(found, [new, old, update, dlc]);
    assert_eq!(found.iter().map(Ticket::slot).collect::<Vec<_>>(), [Slot::Game, Slot::Game, Slot::Update, Slot::Dlc]);
    assert!(grouped(Vec::new()).is_empty());
}

#[test]
fn a_ticket_of_another_kind_counts_as_the_base() {
    assert_eq!(ticket(0x0004_8004_484E_4741, 1).slot(), Slot::Game);
    assert_eq!(ticket(0x0004_0002_0012_6300, 1).slot(), Slot::Game);
}
