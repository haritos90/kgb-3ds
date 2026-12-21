use super::*;
use crate::titles::tickets::{Expected, is_whole};

const EXPECTED: Expected = Expected { title: BOUGHT, id: 6, console: OWN, account: ACCOUNT };

fn record(bytes: Vec<u8>) -> TicketCopy {
    TicketCopy { listed: Some(bytes.len() as u64), bytes }
}

fn whole() -> TicketCopy {
    record(signed_by(BOUGHT, 6, OWN, ACCOUNT))
}

#[test]
fn a_stored_record_of_the_listed_length_with_the_listed_facts_is_whole() {
    assert!(is_whole(&whole(), EXPECTED));
    for other in [
        Expected { title: GONE, ..EXPECTED },
        Expected { id: 7, ..EXPECTED },
        Expected { console: OTHER, ..EXPECTED },
        Expected { account: 0, ..EXPECTED },
    ] {
        assert!(!is_whole(&whole(), other), "{other:?}");
    }
}

#[test]
fn a_copy_without_the_databases_length_or_of_another_length_is_not_whole() {
    assert!(!is_whole(&TicketCopy { listed: None, ..whole() }, EXPECTED));
    assert!(!is_whole(&TicketCopy { listed: Some(0x350 + 4), ..whole() }, EXPECTED));
    let mut longer = whole().bytes;
    longer.extend([0; 4]);
    assert!(!is_whole(&record(longer), EXPECTED));
    let mut shorter = whole().bytes;
    shorter.truncate(shorter.len() - 4);
    assert!(!is_whole(&record(shorter), EXPECTED));
}

#[test]
fn a_copy_with_an_unknown_signature_type_no_issuer_or_a_broken_index_is_not_whole() {
    let broken = |at: usize, value: u8| {
        let mut bytes = whole().bytes;
        bytes[at] = value;
        record(bytes)
    };
    assert!(!is_whole(&broken(3, 0x03), EXPECTED), "RSA-4096 with SHA-256 is not a shop ticket");
    assert!(!is_whole(&broken(SIGNATURE_BYTES, 0), EXPECTED));
    let index = SIGNATURE_BYTES + CONTENT_INDEX_AT;
    for at in [index + 3, index + 15, index + 19] {
        assert!(!is_whole(&broken(at, 0x77), EXPECTED), "{at:#X}");
    }
}
