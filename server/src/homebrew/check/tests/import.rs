//! Table imports from the card and replay refusals.

use super::*;

#[test]
fn an_import_leaves_other_files_in_its_folder() {
    let (root, fs) = card("import-beside");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let branch = Branch::publishing(&list);
    place(&root, &branch.hash, &branch.table);
    let beside = root.join("3ds/kgb/import/notes.txt");
    std::fs::write(&beside, "kept").unwrap();
    assert_eq!(offline(&fs, 10, &stand_in_key()).0, Ok(Outcome::Imported(1)));
    assert!(!waiting(&root));
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "kept");
}

#[test]
fn a_table_on_the_card_is_used_like_a_download_and_removed() {
    let (root, fs) = card("import");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let branch = Branch::publishing(&list);
    place(&root, &branch.hash, &branch.table);
    assert!(has_import(&fs));
    assert_eq!(offline(&fs, 10, &stand_in_key()), (Ok(Outcome::Imported(1)), Vec::new()));
    assert_eq!((on_card(&root), last_checked(&fs)), (list.clone(), 10));
    assert_eq!(std::fs::read(root.join("3ds/kgb/homebrew.sha256")).unwrap(), branch.hash);
    assert!(!waiting(&root) && !has_import(&fs));
    assert!(!root.join("3ds/kgb/import").exists());
    assert!(Outcome::Imported(1).is_new() && !Outcome::Unchanged(1).is_new());
    assert_eq!(Outcome::Imported(1).note().message, Message::HomebrewImported);
    assert_eq!(offline(&fs, 20, &stand_in_key()).0, Err(Failure::NoWifi));
}

#[test]
fn a_broken_table_on_the_card_is_ignored() {
    let (root, fs) = card("import-broken");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let good = Branch::publishing(&list);
    let mut wrong = good.table.clone();
    wrong[14] ^= 0xff;
    let other = Branch::publishing(&Releases { checked: 6, releases: Vec::new() });
    let broken = [
        (&good.hash[..], &wrong[..], Row::TableUnpackFailed),
        (&other.hash[..], &good.table[..], Row::HashMismatch),
        (b"junk\n", &good.table[..], Row::PublishedUnreadable),
    ];
    for (hash, table, why) in broken {
        place(&root, hash, table);
        let (result, warned) = offline(&fs, 10, &stand_in_key());
        assert_eq!((result, warned), (Err(Failure::NoWifi), vec![why]));
        assert!(waiting(&root));
    }
    std::fs::remove_file(root.join("3ds/kgb/import/homebrew.sha256")).unwrap();
    assert!(!has_import(&fs));
    assert!(root.join("3ds/kgb/import").exists());
    let mut branch = Branch::publishing(&list);
    assert_eq!(branch.check(&fs, 10), Ok(Outcome::Updated(1)));
    assert!(branch.warned.is_empty());
    assert!(root.join("3ds/kgb/import/homebrew.tsv.gz").exists());
}

#[test]
fn a_table_on_the_card_needs_the_keys_signature() {
    let (root, fs) = card("import-unsigned");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let branch = Branch::publishing(&list);
    let signature = root.join("3ds/kgb/import/homebrew.sha256.sig");
    let flipped = flipped(&branch.hash);
    let changes: [(&dyn Fn(), Key, Row); 4] = [
        (&|| std::fs::remove_file(&signature).unwrap(), stand_in_key(), Row::PublishedUnsigned),
        (&|| std::fs::write(&signature, &flipped).unwrap(), stand_in_key(), Row::PublishedSignatureWrong),
        (
            &|| std::fs::write(&signature, [0; SIGNATURE_BYTES + 1]).unwrap(),
            stand_in_key(),
            Row::PublishedSignatureWrong,
        ),
        (&|| {}, RELEASE_KEY, Row::PublishedSignatureWrong),
    ];
    for (change, key, why) in changes {
        place(&root, &branch.hash, &branch.table);
        change();
        assert_eq!(offline(&fs, 10, &key), (Err(Failure::NoWifi), vec![why]));
        assert!(has_import(&fs) && !root.join("3ds/kgb/homebrew.tsv").exists());
    }
    let mut online = Branch::publishing(&list);
    std::fs::remove_file(&signature).unwrap();
    assert_eq!(online.check(&fs, 20), Ok(Outcome::Updated(1)));
    assert_eq!(online.warned, [Row::PublishedUnsigned]);
    assert!(waiting(&root));
}

#[test]
fn a_signed_table_older_than_the_kept_one_is_never_kept() {
    let (root, fs) = card("older");
    let kept = Releases { checked: 9, releases: vec![ftpd()] };
    Branch::publishing(&kept).check(&fs, 10).unwrap();
    let older = Releases { checked: 8, releases: vec![Release { version: "v1".into(), ..ftpd() }] };
    let branch = Branch::publishing(&older);
    place(&root, &branch.hash, &branch.table);
    assert_eq!(offline(&fs, 20, &stand_in_key()), (Err(Failure::NoWifi), vec![Row::ListOlder]));
    assert!(waiting(&root));
    let mut network = Branch::publishing(&older);
    let refused = network.check(&fs, 20);
    assert_eq!(refused, Err(Failure::Older));
    assert_eq!(refused.as_ref().map_err(Failure::fault), Err(Row::ListOlder.into()));
    assert_eq!((on_card(&root), last_checked(&fs)), (kept.clone(), 10));
    let line = refused.unwrap_err().note().text(lang::Language::DEFAULT.locale());
    assert_eq!(line, "Check homebrew: homebrew list older than the last one");
    let same = Releases { checked: 9, releases: vec![Release { version: "v2".into(), ..ftpd() }] };
    assert_eq!(Branch::publishing(&same).check(&fs, 30), Ok(Outcome::Updated(1)));
    std::fs::remove_dir_all(root.join("3ds/kgb/import")).unwrap();
    std::fs::write(root.join("3ds/kgb/homebrew.tsv"), Releases { checked: 99, ..kept }.serialize()).unwrap();
    assert_eq!(Branch::publishing(&older).check(&fs, 40), Ok(Outcome::Updated(1)), "only a vouched time counts");
}

#[test]
fn a_signed_time_older_than_the_kept_one_is_refused_from_import_and_network() {
    let (root, fs) = card("older-signed");
    let kept = Releases { checked: 9, releases: vec![ftpd()] };
    let timed = |list: &Releases, signed: u64| {
        let hash = format!("{}\nsigned\t{signed}\n", hash_of(list)).into_bytes();
        Branch { hash, ..Branch::publishing(list) }
    };
    timed(&kept, 200).check(&fs, 10).unwrap();
    let older = Releases { checked: 8, releases: vec![Release { version: "v1".into(), ..ftpd() }] };
    for replay in [timed(&older, 100), timed(&kept, 100), Branch::publishing(&older)] {
        place(&root, &replay.hash, &replay.table);
        assert_eq!(offline(&fs, 20, &stand_in_key()), (Err(Failure::NoWifi), vec![Row::ListOlder]));
        assert!(waiting(&root));
        assert_eq!((on_card(&root), last_checked(&fs)), (kept.clone(), 10));
    }
    std::fs::remove_dir_all(root.join("3ds/kgb/import")).unwrap();
    for mut replay in [timed(&older, 100), timed(&kept, 100), Branch::publishing(&older)] {
        assert_eq!(replay.check(&fs, 20), Err(Failure::Older));
        assert_eq!(replay.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
        assert_eq!((on_card(&root), last_checked(&fs)), (kept.clone(), 10));
    }
    let mut backdated = timed(&older, 300);
    assert_eq!(backdated.check(&fs, 30), Err(Failure::Older));
    assert_eq!((on_card(&root), last_checked(&fs)), (kept.clone(), 10));
    // An older import still lets a newer download through.
    let stale = timed(&older, 100);
    place(&root, &stale.hash, &stale.table);
    let newer = Releases { checked: 11, releases: vec![Release { version: "v3".into(), ..ftpd() }] };
    let mut online = timed(&newer, 300);
    assert_eq!(online.check(&fs, 40), Ok(Outcome::Updated(1)));
    assert_eq!(online.warned, [Row::ListOlder]);
    assert!(waiting(&root));
    assert_eq!((on_card(&root), last_checked(&fs)), (newer, 40));
    // Unchanged saves a missing signature, vouching the kept time.
    let (root, fs) = card("older-upgrade");
    Branch::publishing(&kept).check(&fs, 10).unwrap();
    std::fs::remove_file(root.join("3ds/kgb/homebrew.sha256.sig")).unwrap();
    assert_eq!(Branch::publishing(&kept).check(&fs, 20), Ok(Outcome::Unchanged(1)));
    assert_eq!(Branch::publishing(&older).check(&fs, 30), Err(Failure::Older));
}
