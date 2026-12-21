//! Seeded trees, symlink safety, short-name boundaries and edge operations.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;

use super::{fresh_root, listed, read_file, write_file};
use crate::host::{Folding, HostFs};
use crate::platform::Fs;

#[test]
fn seeded_uppercase_slot_names_never_collide_with_new_entries() {
    let root = fresh_root("seeded-upper-slot");
    fs::create_dir_all(root.join("sub/E-0")).unwrap();
    fs::write(root.join("E-0"), b"keep-root-file").unwrap();
    fs::write(root.join("sub/E-0/keep.txt"), b"keep-dir-child").unwrap();

    let card = HostFs::new(&root).unwrap().with_card_names();
    write_file(&card, "/unrelated.txt", b"new-root-file");
    card.mkdir("/sub/fresh").unwrap();
    write_file(&card, "/sub/other.txt", b"new-sub-file");

    assert_eq!(read_file(&card, "/E-0"), b"keep-root-file");
    assert_eq!(fs::read(root.join("E-0")).unwrap(), b"keep-root-file");
    assert_eq!(read_file(&card, "/unrelated.txt"), b"new-root-file");
    assert_eq!(read_file(&card, "/sub/E-0/keep.txt"), b"keep-dir-child");
    assert_eq!(read_file(&card, "/sub/other.txt"), b"new-sub-file");
    assert!(card.stat("/sub/fresh").unwrap().is_folder);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn pre_existing_slot_symlinks_never_escape_card_root() {
    let base = fresh_root("symlink-slot-escape");
    let (root, outside) = (base.join("card"), base.join("outside"));
    fs::create_dir_all(root.join("dst")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let victim = outside.join("victim.txt");
    let dangling = outside.join("dangling.txt");
    fs::write(&victim, b"untouched").unwrap();
    symlink(&victim, root.join("e-0")).unwrap();
    symlink(&dangling, root.join("e-1")).unwrap();
    for n in 0..=4 {
        symlink(&victim, root.join(format!("dst/e-{n}"))).unwrap();
    }
    fs::write(root.join("dst/E-5"), b"keep-dst-upper").unwrap();

    let card = HostFs::new(&root).unwrap().with_card_names();
    write_file(&card, "/unrelated.txt", b"safe-one");
    write_file(&card, "/another.txt", b"safe-two");
    card.rename("/another.txt", "/dst/moved.txt").unwrap();

    assert_eq!(fs::read(&victim).unwrap(), b"untouched");
    assert!(!dangling.exists());
    assert_eq!(read_file(&card, "/unrelated.txt"), b"safe-one");
    assert_eq!(read_file(&card, "/dst/moved.txt"), b"safe-two");
    assert_eq!(read_file(&card, "/dst/E-5"), b"keep-dst-upper");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn seeded_short_aliases_never_shadow_pre_existing_literal_8_3_files() {
    let root = fresh_root("seeded-alias-shadow");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("FOOBAR_LONG.TXT"), b"long-file").unwrap();
    fs::write(root.join("foobar~1.txt"), b"literal-short").unwrap();

    let card = HostFs::new(&root).unwrap().with_card_names();
    assert_eq!(read_file(&card, "/foobar~1.txt"), b"literal-short");
    assert_eq!(read_file(&card, "/FOOBAR~1.TXT"), b"literal-short");
    assert_eq!(read_file(&card, "/FOOBAR_LONG.TXT"), b"long-file");
    assert_eq!(read_file(&card, "/FOOBAR~2.TXT"), b"long-file");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn switching_to_unicode_folding_recomputes_seeded_short_aliases() {
    let root = fresh_root("refold-seeded-aliases");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("s .txt"), b"spaced").unwrap();
    fs::write(root.join("\u{17f}~1.txt"), b"long-s").unwrap();

    let card = HostFs::new(&root).unwrap().with_card_names().with_folding(Folding::Unicode);
    assert_eq!(read_file(&card, "/\u{17f}~1.txt"), b"long-s");
    assert_eq!(read_file(&card, "/S~1.TXT"), b"long-s");
    assert_eq!(read_file(&card, "/s .txt"), b"spaced");
    assert_eq!(read_file(&card, "/S~2.TXT"), b"spaced");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn remove_file_on_a_directory_reports_is_a_directory() {
    let root = fresh_root("remove-file-dir");
    let card = HostFs::new(&root).unwrap().with_card_names();
    card.mkdir("/folder").unwrap();
    assert_eq!(card.remove_file("/folder").unwrap_err().kind(), io::ErrorKind::IsADirectory);
    assert!(card.stat("/folder").unwrap().is_folder);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rename_validates_destination_length_and_strips_trailing_dots() {
    let root = fresh_root("rename-dest-rules");
    let card = HostFs::new(&root).unwrap().with_card_names().with_path_units(20);
    write_file(&card, "/a.txt", b"body");

    let over = format!("/{}", "n".repeat(20));
    assert_eq!(card.rename("/a.txt", &over).unwrap_err().kind(), io::ErrorKind::InvalidFilename);
    assert_eq!(read_file(&card, "/a.txt"), b"body");

    card.rename("/a.txt", "/b.txt. ").unwrap();
    assert_eq!(card.stat("/a.txt").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(listed(&card, "/"), ["b.txt"]);
    assert_eq!(read_file(&card, "/b.txt"), b"body");
    assert_eq!(read_file(&card, "/b.txt."), b"body");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn short_alias_boundaries_dotfiles_toggle_and_shrink_work() {
    let root = fresh_root("short-edges-shrink");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("seeded_long.txt"), b"seeded").unwrap();

    // Toggling short names off then back on restores aliases.
    let card = HostFs::new(&root)
        .unwrap()
        .with_card_names()
        .with_short_names(false)
        .with_short_names(true)
        .without_path_limit();
    assert_eq!(read_file(&card, "/SEEDED~1.TXT"), b"seeded");

    // Exact 8.3 fits; 9.3 and 8.4 get aliases.
    write_file(&card, "/12345678.123", b"exact");
    assert_eq!(card.stat("/123456~1.123").unwrap_err().kind(), io::ErrorKind::NotFound);
    write_file(&card, "/123456789.123", b"long-stem");
    assert_eq!(read_file(&card, "/123456~1.123"), b"long-stem");
    write_file(&card, "/abcdefgh.1234", b"long-ext");
    assert_eq!(read_file(&card, "/ABCDEF~1.123"), b"long-ext");

    // Single-dot dotfile gets an uppercase 8.3 alias.
    write_file(&card, "/.env", b"secret");
    assert_eq!(read_file(&card, "/ENV~1"), b"secret");
    assert!(listed(&card, "/").iter().any(|name| name == ".env"));

    // Shrink works via folded case, short alias and long name.
    write_file(&card, "/Notes.txt", b"0123456789");
    card.shrink("/NOTES.TXT", 4).unwrap();
    assert_eq!((read_file(&card, "/Notes.txt"), card.stat("/Notes.txt").unwrap().size), (b"0123".to_vec(), 4));

    card.shrink("/SEEDED~1.TXT", 3).unwrap();
    assert_eq!(read_file(&card, "/seeded_long.txt"), b"see");

    let long = format!("/{}", "\u{6f22}".repeat(255));
    write_file(&card, &long, b"abcdefgh");
    card.shrink(&long, 5).unwrap();
    assert_eq!((read_file(&card, &long), card.stat(&long).unwrap().size), (b"abcde".to_vec(), 5));
    let _ = fs::remove_dir_all(&root);
}
