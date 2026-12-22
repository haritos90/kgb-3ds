//! Tables placed on the card.

use super::*;
use crate::homebrew::tests::swapped::Swapped;

/// Places a table, its hash and the stand-in's signature.
fn place(root: &Path, hash: &[u8], table: &[u8]) {
    let folder = root.join("3ds/kgb/import");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(HASH_NAME), hash).unwrap();
    std::fs::write(folder.join("homebrew.sha256.sig"), stand_in_signature(hash)).unwrap();
    std::fs::write(folder.join(TABLE_NAME), table).unwrap();
}

fn waiting(root: &Path) -> bool {
    let names = ["homebrew.tsv", "homebrew.sha256", "homebrew.sha256.sig"];
    names.iter().any(|name| root.join("3ds/kgb/import").join(name).exists())
}

#[test]
fn an_import_leaves_other_files_in_its_folder() {
    let (root, fs) = card("import-beside");
    let site = Site::publishing(&[paddle()]);
    place(&root, &site.hash, &site.table);
    let beside = root.join("3ds/kgb/import/notes.txt");
    std::fs::write(&beside, "kept").unwrap();
    assert_eq!(offline(&fs, 10, &stand_in_key()).0, Ok(Outcome::Imported(1)));
    assert!(!waiting(&root));
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "kept");
}

#[test]
fn a_table_on_the_card_is_used_like_a_download_and_removed() {
    let (root, fs) = card("import");
    let site = Site::publishing(&[paddle()]);
    place(&root, &site.hash, &site.table);
    assert!(has_import(&fs));
    assert_eq!(offline(&fs, 10, &stand_in_key()), (Ok(Outcome::Imported(1)), Vec::new()));
    assert_eq!((Releases::kept(&fs).releases, last_checked(&fs)), (vec![paddle()], 10));
    assert_eq!(kept(&root, "homebrew.sha256"), site.hash);
    assert_eq!(kept(&root, "homebrew.sha256.sig"), stand_in_signature(&site.hash));
    assert!(!waiting(&root) && !has_import(&fs));
    assert!(!root.join("3ds/kgb/import").exists());
    assert!(Outcome::Imported(1).is_new() && !Outcome::Unchanged(1).is_new());
    assert_eq!(note(Outcome::Imported(1)).message, Message::HomebrewImported);
    assert_eq!(offline(&fs, 20, &stand_in_key()).0, Err(Failure::NoWifi));
}

#[test]
fn a_table_swapped_while_it_is_checked_is_never_kept() {
    let (root, fs) = card("import-swapped");
    let site = Site::publishing(&[paddle()]);
    place(&root, &site.hash, &site.table);
    let other = published(&[newer()]).into_bytes();
    let fs = Swapped::new(fs, TABLE, root.join("3ds/kgb/import/homebrew.tsv"), other.clone());
    assert_eq!(offline(&fs, 10, &stand_in_key()), (Ok(Outcome::Imported(1)), Vec::new()));
    assert_eq!(hash_of(&kept(&root, "homebrew.tsv")), kept(&root, "homebrew.sha256"));
    assert_eq!(std::fs::read(root.join("3ds/kgb/import/homebrew.tsv")).unwrap(), other, "what came later stays");
}

#[test]
fn a_broken_table_on_the_card_is_ignored() {
    let (root, fs) = card("import-broken");
    let good = Site::publishing(&[paddle()]);
    let mut wrong = good.table.clone();
    wrong[14] ^= 0xff;
    let other = Site::publishing(&[app("Other", "v1", "")]);
    let empty = Site::publishing(&[]);
    let broken = [
        (&good.hash[..], &wrong[..], Row::HashMismatch),
        (&other.hash[..], &good.table[..], Row::HashMismatch),
        (&empty.hash[..], &empty.table[..], Row::PublishedUnreadable),
        (b"junk\n", &good.table[..], Row::PublishedUnreadable),
    ];
    for (hash, table, why) in broken {
        place(&root, hash, table);
        assert_eq!(offline(&fs, 10, &stand_in_key()), (Err(Failure::NoWifi), vec![why]));
        assert!(waiting(&root));
    }
    std::fs::remove_file(root.join("3ds/kgb/import/homebrew.sha256")).unwrap();
    assert!(!has_import(&fs));
    let mut site = Site::publishing(&[paddle()]);
    assert_eq!(site.check(&fs, 10), Ok(Outcome::Updated(1)));
    assert!(site.warned.is_empty());
    assert!(root.join("3ds/kgb/import/homebrew.tsv").exists());
}

#[test]
fn a_table_on_the_card_needs_the_keys_signature() {
    let (root, fs) = card("import-unsigned");
    let site = Site::publishing(&[paddle()]);
    let signature = root.join("3ds/kgb/import/homebrew.sha256.sig");
    let flipped = flipped(&site.hash);
    let changes: [(&dyn Fn(), Key, Row); 4] = [
        (&|| std::fs::remove_file(&signature).unwrap(), stand_in_key(), Row::PublishedUnsigned),
        (&|| std::fs::write(&signature, &flipped).unwrap(), stand_in_key(), Row::PublishedSignatureWrong),
        (
            &|| std::fs::write(&signature, [0; SIGNATURE_BYTES + 1]).unwrap(),
            stand_in_key(),
            Row::PublishedSignatureWrong,
        ),
        (&|| {}, TABLE_KEY, Row::PublishedSignatureWrong),
    ];
    for (change, key, why) in changes {
        place(&root, &site.hash, &site.table);
        change();
        assert_eq!(offline(&fs, 10, &key), (Err(Failure::NoWifi), vec![why]));
        assert!(has_import(&fs) && !root.join("3ds/kgb/homebrew.tsv").exists());
    }
    let mut online = Site::publishing(&[paddle()]);
    std::fs::remove_file(&signature).unwrap();
    assert_eq!(online.check(&fs, 20), Ok(Outcome::Updated(1)));
    assert_eq!(online.warned, [Row::PublishedUnsigned]);
    assert!(waiting(&root));
}
