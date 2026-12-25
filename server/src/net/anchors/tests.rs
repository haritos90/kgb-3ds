use super::*;
use crate::net::tls13::tests::checks::Made;
use crate::x509::tests::{CAPTURED, HOSTS, certificates};
use crate::x509::{Refusal, Untrusted};

/// The carried list's commit time, in seconds since 1970.
const LISTED: u64 = 1_794_873_357;

#[test]
fn the_carried_list_reads_whole() {
    assert_eq!((roots().list().len(), listed()), (111, LISTED));
    assert!(roots().list().iter().all(|root| root.subject.first() == Some(&0x30) && root.key.first() == Some(&0x30)));
}

#[test]
fn the_carried_list_keeps_each_roots_own_limits() {
    let mut limited: Vec<(Option<u64>, Option<u32>)> = roots()
        .list()
        .iter()
        .map(|root| (root.distrust_after, root.path_length))
        .filter(|limits| *limits != (None, None))
        .collect();
    limited.sort_unstable();
    // Izenpe, Firmaprofesional, DigiCert G4, emSign G1; NetLock Arany.
    let dated = [(1_776_297_599, None), (1_785_999_660, Some(1)), (1_789_430_399, None), (1_794_873_599, None)];
    let expected: Vec<_> =
        [(None, Some(4))].into_iter().chain(dated.map(|(date, length)| (Some(date), length))).collect();
    assert_eq!(limited, expected);
}

#[test]
fn the_carried_list_holds_the_subjects_nss_limits_in_its_own_code() {
    let names: [&[u8]; 2] = [b"IGC/A", b"TUBITAK Kamu SM SSL Kok Sertifikasi - Surum 1"];
    assert_eq!(roots().limited().len(), names.len());
    for (subject, name) in roots().limited().iter().zip(names) {
        assert_eq!(subject.first(), Some(&0x30));
        assert!(subject.windows(name.len()).any(|part| part == name), "{name:?}");
        assert!(roots().list().iter().all(|root| root.subject != *subject));
    }
}

#[test]
fn fetches_check_at_the_apps_date_or_a_later_signed_time() {
    let anchors = carried();
    assert!(std::ptr::eq(anchors.roots, roots()), "every fetch shares the chains that passed");
    assert!(anchors.floor == floor::built() && floor::built() >= LISTED);
    floor::FLOOR.lift(floor::built() + 1, floor::built() + 1);
    assert_eq!(carried().floor, floor::built() + 1, "a signed time moves it");
}

#[test]
fn every_captured_public_chain_reaches_a_carried_root() {
    let roots = read(LIST).unwrap();
    for (host, chain, _) in HOSTS {
        let checked = roots.check(&certificates(chain), host, CAPTURED);
        assert!(checked.is_ok(), "{host}: {checked:?}");
    }
}

#[test]
fn a_chain_to_a_root_not_carried_is_refused() {
    let (chain, _) = Made::new().chain("files.example.net");
    let chain: Vec<&[u8]> = chain.iter().map(Vec::as_slice).collect();
    let checked = roots().check(&chain, "files.example.net", CAPTURED);
    assert_eq!(checked.err(), Some(Refusal::UnknownAuthority(Untrusted::NoRoot)));
}

#[test]
fn a_damaged_list_reads_as_none() {
    assert!(read(LIST).is_some());
    let mut longer = LIST.to_vec();
    longer.push(0);
    let mut renamed = LIST.to_vec();
    renamed[0] ^= 1;
    for damaged in [longer.as_slice(), renamed.as_slice()] {
        assert!(read(damaged).is_none());
    }
    for cut in 0..LIST.len() {
        assert!(read(&LIST[..cut]).is_none(), "cut at {cut}");
    }
    // The limited subjects' count, raised or lowered by one.
    let limited = roots().limited();
    let at = LIST.len() - limited.iter().map(|subject| LENGTH_BYTES + subject.len()).sum::<usize>() - COUNT_BYTES;
    for count in [limited.len() + 1, limited.len() - 1] {
        let mut miscounted = LIST.to_vec();
        miscounted[at..at + COUNT_BYTES].copy_from_slice(&u16::try_from(count).unwrap().to_be_bytes());
        assert!(read(&miscounted).is_none(), "count {count}");
    }
}
