//! Tables placed on the card.

use super::*;
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::homebrew::tests::swapped::Swapped;
use crate::state::State;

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

/// The files in the import folder, by name.
fn placed(root: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(root.join("3ds/kgb/import")).unwrap();
    let mut names: Vec<String> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort_unstable();
    names
}

/// What a refused table leaves in the import folder.
const REFUSED: [&str; 3] = ["homebrew.sha256.refused", "homebrew.sha256.sig.refused", "homebrew.tsv.refused"];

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
fn a_table_the_card_fails_to_keep_waits_for_the_next_check() {
    let (root, fs) = card("import-again");
    let site = Site::publishing(&[paddle()]);
    place(&root, &site.hash, &site.table);
    let at: Moment = Box::new(|op| matches!(op, Op::Rename(_, RELEASES_FILE)).then_some(Act::Fail));
    let failing = Snag { inner: fs, state: State::new(Settings::default()), at };
    let (failed, warned) = offline(&failing, 10, &stand_in_key());
    let fs = failing.inner;
    assert!(matches!(failed, Err(Failure::NotSaved(_))) && warned.is_empty());
    assert_eq!(placed(&root), ["homebrew.sha256", "homebrew.sha256.sig", "homebrew.tsv"]);
    // A signature the card fails to read is not wrong.
    let signature = root.join("3ds/kgb/import/homebrew.sha256.sig");
    std::fs::remove_file(&signature).unwrap();
    std::fs::create_dir(&signature).unwrap();
    let (failed, warned) = offline(&fs, 10, &stand_in_key());
    assert_eq!((failed, warned.len(), has_import(&fs)), (Err(Failure::NoWifi), 1, true));
    std::fs::remove_dir(&signature).unwrap();
    std::fs::write(&signature, stand_in_signature(&site.hash)).unwrap();
    assert_eq!(offline(&fs, 10, &stand_in_key()), (Ok(Outcome::Imported(1)), Vec::new()));
}

#[test]
fn a_refused_tables_line_names_its_folder_and_file() {
    let (root, fs) = card("import-named");
    let site = Site::publishing(&[paddle()]);
    let mut lines = Vec::new();
    for hash in [hash_of(b"another"), b"junk\n".to_vec()] {
        place(&root, &hash, &site.table);
        let no_network = &mut |_: &str, _: &mut Take<'_>| Err(FetchError::NoNetwork.into());
        let warn = &mut |note: Note| lines.push(note.text(lang::Language::DEFAULT.locale()));
        check(&fs, 10, &stand_in_key(), &Floor::new(), no_network, warn).unwrap_err();
    }
    let expected = [
        "Check homebrew: table hash mismatch (/3ds/kgb/import/homebrew.tsv.refused)",
        "Check homebrew: published file unreadable (Hash, /3ds/kgb/import/homebrew.tsv.refused)",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_broken_table_on_the_card_is_set_aside_and_told_once() {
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
        assert_eq!(placed(&root), REFUSED);
        assert_eq!(std::fs::read(root.join("3ds/kgb/import/homebrew.tsv.refused")).unwrap(), table);
        assert_eq!(offline(&fs, 10, &stand_in_key()), (Err(Failure::NoWifi), Vec::new()));
        assert!(!root.join("3ds/kgb/homebrew.tsv.part").exists());
    }
    place(&root, &good.hash, &good.table);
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
        assert!(!has_import(&fs) && !root.join("3ds/kgb/homebrew.tsv").exists());
        let has_signature = why != Row::PublishedUnsigned;
        assert_eq!(placed(&root).iter().any(|name| name == REFUSED[1]), has_signature, "one set is kept");
    }
    let mut online = Site::publishing(&[paddle()]);
    place(&root, &site.hash, &site.table);
    std::fs::remove_file(&signature).unwrap();
    assert_eq!(online.check(&fs, 20), Ok(Outcome::Updated(1)));
    assert_eq!(online.warned, [Row::PublishedUnsigned]);
    assert!(!waiting(&root));
}

#[test]
fn a_table_whose_check_was_cut_off_is_checked_again_after_a_start() {
    let (root, fs) = card("import-cut");
    let site = Site::publishing(&[paddle()]);
    let part = root.join("3ds/kgb/homebrew.tsv.part");
    // The power went once the table was moved.
    let cut = |bytes: &[u8]| {
        place(&root, &site.hash, bytes);
        std::fs::rename(root.join("3ds/kgb/import/homebrew.tsv"), &part).unwrap();
        assert!(!has_import(&fs));
        assert_eq!(last_checked(&fs), 0);
    };
    cut(&site.table);
    assert!(has_import(&fs) && !part.exists(), "the start put it back");
    assert_eq!(offline(&fs, 10, &stand_in_key()), (Ok(Outcome::Imported(1)), Vec::new()));
    std::fs::remove_file(root.join("3ds/kgb/homebrew.tsv")).unwrap();
    // One that is not whole is refused and told.
    cut(&site.table[1..]);
    assert_eq!(offline(&fs, 20, &stand_in_key()), (Err(Failure::NoWifi), vec![Row::HashMismatch]));
    assert_eq!(placed(&root), REFUSED);
}

#[test]
fn a_download_cut_off_is_no_import() {
    let (root, fs) = card("import-none");
    let part = root.join("3ds/kgb/homebrew.tsv.part");
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    std::fs::write(&part, "half").unwrap();
    assert_eq!(last_checked(&fs), 0);
    assert!(part.exists() && !root.join("3ds/kgb/import").exists());
    // A table that waits is not replaced by it.
    let site = Site::publishing(&[paddle()]);
    place(&root, &site.hash, &site.table);
    assert_eq!(offline(&fs, 10, &stand_in_key()), (Ok(Outcome::Imported(1)), Vec::new()));
}
