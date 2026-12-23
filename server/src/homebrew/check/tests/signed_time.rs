//! The signed time of a hash file orders the tables.

use super::*;
use crate::net::anchors::floor::built;

const DAY: u64 = 86_400;
const SIGNED: u64 = 1_795_700_000;

/// `site` with its hash file signed at `seconds`.
fn timed(site: Site, seconds: u64) -> Site {
    let hash = [site.hash.as_slice(), format!("signed\t{seconds}\n").as_bytes()].concat();
    Site { hash, ..site }
}

/// Places what `site` publishes on the card.
fn place(root: &Path, site: &Site) {
    let folder = root.join("3ds/kgb/import");
    std::fs::create_dir_all(&folder).unwrap();
    let signature = stand_in_signature(&site.hash);
    for (name, bytes) in WHOLE.into_iter().zip([&site.hash, &signature, &site.table]) {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
}

/// Tables not signed after the newer one.
fn replays() -> [Site; 4] {
    let older = || Site::publishing(&[paddle()]);
    [
        timed(older(), SIGNED - 1),
        timed(Site::publishing(&[newer()]), SIGNED - 1),
        older(),
        // The same time names one table alone.
        timed(older(), SIGNED),
    ]
}

#[test]
fn a_table_signed_before_the_kept_one_is_refused_from_the_site_and_the_card() {
    let (root, fs) = card("older");
    assert_eq!(timed(Site::publishing(&[newer()]), SIGNED).check(&fs, 10), Ok(Outcome::Updated(1)));
    let files = || WHOLE.map(|name| kept(&root, name));
    let before = files();
    for mut replay in replays() {
        assert_eq!(replay.check(&fs, 20), Err(Failure::Older));
        assert_eq!(replay.asked, WHOLE[..2]);
        place(&root, &replay);
        assert_eq!(offline(&fs, 20, &stand_in_key()), (Err(Failure::NoWifi), vec![Row::ListOlder]));
        assert!(!has_import(&fs) && root.join("3ds/kgb/import/homebrew.tsv.refused").exists());
        assert_eq!((files(), last_checked(&fs)), (before.clone(), 10));
    }
    // Refused without the table too: nothing older comes back.
    std::fs::remove_file(root.join("3ds/kgb/homebrew.tsv")).unwrap();
    assert_eq!(timed(Site::publishing(&[paddle()]), SIGNED - 1).check(&fs, 30), Err(Failure::Older));
    let mut later = timed(Site::publishing(&[paddle()]), SIGNED + 1);
    assert_eq!(later.check(&fs, 40), Ok(Outcome::Updated(1)));
    let text = failure_note(&Failure::Older).text(lang::Language::DEFAULT.locale());
    assert_eq!(text, "Check homebrew: table older than the last one");
}

#[test]
fn an_older_table_on_the_card_still_lets_a_newer_download_through() {
    let (root, fs) = card("older-import");
    timed(Site::publishing(&[paddle()]), SIGNED).check(&fs, 10).unwrap();
    place(&root, &timed(Site::publishing(&[app("Relay", "v1", "")]), SIGNED - 1));
    let mut site = timed(Site::publishing(&[newer()]), SIGNED + 1);
    assert_eq!(site.check(&fs, 20), Ok(Outcome::Updated(1)));
    assert_eq!((site.warned, Releases::kept(&fs).releases), (vec![Row::ListOlder], vec![newer()]));
}

#[test]
fn the_same_table_signed_later_moves_the_kept_time_alone() {
    let (root, fs) = card("signed-later");
    Site::publishing(&[paddle()]).check(&fs, 10).unwrap();
    for seconds in [SIGNED, SIGNED + DAY] {
        let mut later = timed(Site::publishing(&[paddle()]), seconds);
        assert_eq!(later.check(&fs, 20), Ok(Outcome::Unchanged(1)));
        assert_eq!(
            (later.asked.as_slice(), kept(&root, "homebrew.sha256")),
            (&WHOLE.map(String::from)[..2], later.hash)
        );
    }
    assert_eq!(timed(Site::publishing(&[newer()]), SIGNED).check(&fs, 30), Err(Failure::Older));
}

#[test]
fn a_kept_table_without_a_time_gives_way_to_any() {
    let (_, fs) = card("untimed");
    Site::publishing(&[newer()]).check(&fs, 10).unwrap();
    assert_eq!(Site::publishing(&[paddle()]).check(&fs, 20), Ok(Outcome::Updated(1)));
    assert_eq!(timed(Site::publishing(&[newer()]), 5).check(&fs, 30), Ok(Outcome::Updated(1)));
}

#[test]
fn what_an_older_release_kept_reads_well() {
    let table = published(&[newer()]).into_bytes();
    let digest = hex(&Sha256::digest(&table)).to_ascii_lowercase();
    let timed_file = format!("{digest}\nsigned\t1795700000\n").into_bytes();
    let cases = [
        // The hash alone; with its time; under another key.
        (format!("{digest}\n").into_bytes(), stand_in_signature as Signer, Ok(Outcome::Updated(1))),
        (timed_file.clone(), stand_in_signature, Err(Failure::Older)),
        (timed_file, flipped, Ok(Outcome::Updated(1))),
    ];
    for (file, sign, ending) in cases {
        let (root, fs) = card("former-kept");
        let folder = root.join("3ds/kgb");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, bytes) in WHOLE.into_iter().zip([&file, &sign(&file), &table]) {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        assert_eq!(Site::publishing(&[paddle()]).check(&fs, 20), ending);
        let mut today = timed(Site::publishing(&[paddle()]), SIGNED + DAY);
        assert!(today.check(&fs, 30).is_ok());
        assert_eq!((kept(&root, "homebrew.sha256"), kept(&root, "homebrew.tsv")), (today.hash, today.table));
    }
}

#[test]
fn only_an_accepted_time_lifts_the_certificate_floor() {
    let (root, fs) = card("floor");
    let ahead = |days: u64| built() + days * DAY;
    let checked = |mut site: Site| (site.check(&fs, ahead(9)), site.floor.now());
    let site = |app: Release, days: u64| timed(Site::publishing(&[app]), ahead(days));
    assert_eq!(checked(site(newer(), 2)), (Ok(Outcome::Updated(1)), ahead(2)));
    assert_eq!(checked(site(paddle(), 1)), (Err(Failure::Older), built()));
    let forged = Site { sign: Some(flipped), ..site(paddle(), 9) };
    assert_eq!(checked(forged), (Err(Failure::BadSignature), built()));
    place(&root, &site(paddle(), 3));
    assert_eq!(checked(site(newer(), 9)), (Ok(Outcome::Imported(1)), ahead(3)));
    // At the next start, from the card alone.
    for (key, now) in [(stand_in_key(), ahead(3)), (TABLE_KEY, built())] {
        let floor = Floor::new();
        TABLE.lift(&fs, ahead(9), &key, &floor);
        assert_eq!(floor.now(), now);
    }
}

#[test]
fn a_table_signed_far_ahead_ends_no_certificate_before_the_console_does() {
    let (root, fs) = card("floor-ahead");
    let ahead = |days: u64| built() + days * DAY;
    let mut site = timed(Site::publishing(&[newer()]), ahead(400));
    assert_eq!((site.check(&fs, ahead(1)), site.floor.now()), (Ok(Outcome::Updated(1)), ahead(1)));
    let lifted = |now: u64| {
        let floor = Floor::new();
        TABLE.lift(&fs, now, &stand_in_key(), &floor);
        floor.now()
    };
    assert_eq!([0, ahead(1), ahead(500)].map(lifted), [built(), ahead(1), ahead(400)]);
    // From the card, on a console whose clock is unset.
    place(&root, &timed(Site::publishing(&[newer()]), ahead(401)));
    let mut site = Site::publishing(&[newer()]);
    assert_eq!((site.check(&fs, 0), site.floor.now()), (Ok(Outcome::Imported(1)), built()));
}

#[test]
fn a_table_whose_hash_file_was_deleted_starts_afresh() {
    let (root, fs) = card("afresh");
    timed(Site::publishing(&[newer()]), SIGNED + DAY).check(&fs, 10).unwrap();
    let mut correct = timed(Site::publishing(&[paddle()]), SIGNED);
    assert_eq!(correct.check(&fs, 20), Err(Failure::Older));
    std::fs::remove_file(root.join("3ds/kgb/homebrew.sha256")).unwrap();
    assert_eq!(correct.check(&fs, 30), Ok(Outcome::Updated(1)));
    assert_eq!(correct.check(&fs, 40), Ok(Outcome::Unchanged(1)));
}
