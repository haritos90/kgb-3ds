use std::io::Read;
use std::path::{Path, PathBuf};

use super::*;
use crate::bytes::hex;
use crate::card::aside_path;
use crate::failure::Failure as Row;
use crate::homebrew::check::Published;
use crate::homebrew::fetch::{DATA_BASE, FetchError};
use crate::homebrew::update::Take;
use crate::host::HostFs;
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::storage::{HASH_FILE, HASH_SIGNATURE_FILE};

/// The first bytes of an icon, `tag` after them.
fn png(tag: u8) -> Vec<u8> {
    [PNG_START, &ICON_SIDE.to_be_bytes(), &ICON_SIDE.to_be_bytes(), &[tag; 9]].concat()
}

/// An index entry as published.
fn entry(app: u64, at: u32, size: u32) -> Vec<u8> {
    [&app.to_be_bytes()[..], &at.to_le_bytes(), &size.to_le_bytes()].concat()
}

/// A file of `entries`, sound or not, then `rest`.
fn file(entries: &[Vec<u8>], rest: &[u8]) -> Vec<u8> {
    [MAGIC, &(entries.len() as u32).to_le_bytes(), &entries.concat(), rest].concat()
}

/// The icons of the named apps, as published.
fn published(icons: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut icons: Vec<_> = icons.iter().map(|(name, png)| (key_of(name), png.as_slice())).collect();
    icons.sort_unstable();
    let mut at = HEAD_BYTES + icons.len() * ENTRY_BYTES;
    let entries = icons.iter().map(|(app, png)| {
        at += png.len();
        entry(*app, (at - png.len()) as u32, png.len() as u32)
    });
    let entries: Vec<Vec<u8>> = entries.collect();
    file(&entries, &icons.iter().map(|(_, png)| *png).collect::<Vec<_>>().concat())
}

fn two() -> Vec<u8> {
    published(&[("Paddle", png(1)), ("Relay", png(2))])
}

struct Card {
    root: PathBuf,
    fs: HostFs,
}

impl Card {
    fn new(name: &str) -> Card {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-icons-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
        Card { fs: HostFs::new(&root).unwrap(), root }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches('/'))
    }

    /// Keeps a signed hash file whose third line is `line`.
    fn keep_hash(&self, line: &str) {
        let hash = format!("{}\nsigned\t1795700000\n{line}", "0123456789abcdef".repeat(4)).into_bytes();
        std::fs::write(self.at(HASH_FILE), &hash).unwrap();
        std::fs::write(self.at(HASH_SIGNATURE_FILE), stand_in_signature(&hash)).unwrap();
    }

    /// Keeps the signed hash that names `icons`.
    fn name(&self, icons: &[u8]) {
        self.keep_hash(&format!("icons\t{}\n", &hex(&Sha256::digest(icons)).to_ascii_lowercase()[..32]));
    }

    /// Follows the hash to a site with `icons`.
    fn follow(&self, icons: &[u8]) -> (Result<Option<Icons>, Failure>, Vec<String>) {
        let mut asked = Vec::new();
        let get = &mut |url: &str, take: &mut Take<'_>| {
            asked.push(url.to_string());
            take(&mut &icons[..])
        };
        (follow(&self.fs, &stand_in_key(), get), asked)
    }

    fn kept(&self) -> Option<Vec<u8>> {
        std::fs::read(self.at(ICONS_FILE)).ok()
    }

    fn has_part(&self) -> bool {
        Path::exists(&self.at(&card::part_path(ICONS_FILE)))
    }
}

#[test]
fn the_icons_a_signed_hash_names_are_fetched_once_and_read_by_name() {
    let card = Card::new("fetched");
    card.name(&two());
    let (icons, asked) = card.follow(&two());
    let icons = icons.unwrap().unwrap();
    assert_eq!(asked, [format!("{DATA_BASE}/homebrew.icons")]);
    assert_eq!((card.kept(), card.has_part(), icons.len()), (Some(two()), false, 2));
    let read = |name: &str| (icons.has(name), icons.png(&card.fs, name));
    assert_eq!(read("Paddle"), (true, Some(png(1))));
    assert_eq!(read("Relay"), (true, Some(png(2))));
    assert_eq!((read("paddle"), read("")), ((false, None), (false, None)));
    assert_eq!(Icons::read(&card.fs), icons);
    assert_eq!(card.follow(&two()), (Ok(None), Vec::new()));
}

#[test]
fn an_app_is_named_by_the_start_of_its_name_hashed() {
    assert_eq!(key_of("abc"), 0xBA78_16BF_8F01_CFEA);
    assert_eq!(size_of::<Place>(), ENTRY_BYTES);
}

#[test]
fn without_a_signed_line_nothing_is_asked_and_the_kept_icons_stay() {
    let card = Card::new("unnamed");
    assert_eq!(card.follow(&two()), (Ok(None), Vec::new()));
    std::fs::write(card.at(ICONS_FILE), two()).unwrap();
    card.keep_hash("");
    assert_eq!(card.follow(&[]), (Ok(None), Vec::new()));
    card.name(b"others");
    std::fs::write(card.at(HASH_SIGNATURE_FILE), stand_in_signature(b"another file")).unwrap();
    assert_eq!(card.follow(&[]), (Ok(None), Vec::new()));
    assert_eq!((card.kept(), Icons::read(&card.fs).len()), (Some(two()), 2));
}

#[test]
fn a_fetch_that_fails_keeps_the_old_icons_and_is_tried_again() {
    let card = Card::new("failed");
    std::fs::write(card.at(ICONS_FILE), two()).unwrap();
    let new = published(&[("Paddle", png(3))]);
    let unsound = published(&[("Paddle", vec![0; MAX_ICON_BYTES as usize + 1])]);
    let huge = vec![0; MAX_FILE_BYTES as usize + 1];
    let endings = [
        (&new, &new[1..], Failure::Unreadable(Row::HashMismatch.into())),
        (&new, &[][..], Failure::Unreadable(Row::HashMismatch.into())),
        (&unsound, &unsound[..], Published::Icons.unreadable()),
        (&huge, &huge[..], Failure::Unreadable(Row::ReplyTooLarge.into())),
    ];
    for (named, served, why) in endings {
        card.name(named);
        let (kept, asked) = card.follow(served);
        assert_eq!((kept, asked.len()), (Err(why), 1));
        assert_eq!((card.kept(), card.has_part()), (Some(two()), false));
    }
    card.name(&new);
    let gone = &mut |_: &str, _: &mut Take<'_>| Err(FetchError::Status(404, None).into());
    assert_eq!(follow(&card.fs, &stand_in_key(), gone), Err(Failure::Answered(404, None)));
    let icons = card.follow(&new).0.unwrap().unwrap();
    assert_eq!((card.kept(), icons.png(&card.fs, "Paddle")), (Some(new), Some(png(3))));
}

#[test]
fn a_body_that_breaks_off_leaves_no_part() {
    struct Broken(bool);
    impl Read for Broken {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(std::io::ErrorKind::ConnectionReset.into());
            }
            buffer[0] = b'U';
            Ok(1)
        }
    }
    let card = Card::new("broken-off");
    card.name(&two());
    let get = &mut |_: &str, take: &mut Take<'_>| take(&mut Broken(false));
    assert!(matches!(follow(&card.fs, &stand_in_key(), get), Err(Failure::Unreachable(_))));
    assert_eq!((card.kept(), card.has_part()), (None, false));
}

#[test]
fn an_index_that_does_not_hold_is_not_used() {
    let card = Card::new("unsound");
    let icon = png(1);
    let size = icon.len() as u32;
    let one = |at: u32, size: u32| file(&[entry(5, at, size)], &icon);
    let pair = |first: u64, second: u64| file(&[entry(first, 40, size), entry(second, 40, size)], &icon);
    let mut other_magic = one(24, size);
    other_magic[3] = b'2';
    let mut many = file(&[], &vec![0; (MAX_ICONS + 1) * ENTRY_BYTES]);
    many[4..8].copy_from_slice(&(MAX_ICONS as u32 + 1).to_le_bytes());
    let mut endless = one(24, size);
    endless[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut past_end = one(24, size);
    past_end[4..8].copy_from_slice(&9_u32.to_le_bytes());
    let sound = [one(24, size), one(24, 0), pair(1, 2), file(&[], &[])];
    let unsound = [
        Vec::new(),
        MAGIC.to_vec(),
        other_magic,
        many,
        endless,
        past_end,
        one(23, size),
        one(0, size),
        one(25, size),
        one(24, size + 1),
        one(u32::MAX, size),
        one(24, u32::MAX),
        one(u32::MAX, u32::MAX),
        pair(2, 1),
        pair(2, 2),
        file(&[entry(5, 24, size)], &vec![0; MAX_FILE_BYTES as usize]),
    ];
    let is_sound = |bytes: &Vec<u8>| {
        std::fs::write(card.at(ICONS_FILE), bytes).unwrap();
        Icons::of(&card.fs, ICONS_FILE).is_ok()
    };
    assert!(sound.iter().all(is_sound));
    let used: Vec<usize> = (0..unsound.len()).filter(|at| is_sound(&unsound[*at])).collect();
    assert!(used.is_empty(), "{used:?}");
    assert!(Icons::read(&card.fs).is_empty());
}

#[test]
fn what_is_no_icon_or_lies_in_another_file_is_not_given() {
    let card = Card::new("no-icon");
    let wide = [PNG_START, &96_u32.to_be_bytes(), &ICON_SIDE.to_be_bytes()].concat();
    let bytes =
        published(&[("Paddle", png(1)), ("Relay", b"GIF89a".to_vec()), ("Wide", wide), ("Cut", png(1)[..20].to_vec())]);
    std::fs::write(card.at(ICONS_FILE), &bytes).unwrap();
    let icons = Icons::read(&card.fs);
    let given = || ["Paddle", "Relay", "Wide", "Cut"].map(|name| icons.png(&card.fs, name).is_some());
    assert_eq!((icons.len(), given()), (4, [true, false, false, false]));
    std::fs::write(card.at(ICONS_FILE), [bytes.as_slice(), &[0]].concat()).unwrap();
    assert_eq!(given(), [false; 4]);
    std::fs::remove_file(card.at(ICONS_FILE)).unwrap();
    assert_eq!(given(), [false; 4]);
}

#[test]
fn a_save_cut_between_its_renames_keeps_the_icons() {
    let card = Card::new("cut");
    card.name(&two());
    std::fs::write(card.at(&aside_path(ICONS_FILE)), two()).unwrap();
    assert_eq!(Icons::read(&card.fs).len(), 2);
    std::fs::rename(card.at(ICONS_FILE), card.at(&aside_path(ICONS_FILE))).unwrap();
    assert_eq!((card.follow(&[]), card.kept()), ((Ok(None), Vec::new()), Some(two())));
}

#[test]
fn a_failed_fetch_has_its_own_line() {
    let text = |failure: Failure| failure_note(&failure).text(lang::Language::DEFAULT.locale());
    assert_eq!(text(Published::Icons.unreadable()), "Check homebrew icons: published file unreadable (Icons)");
    assert_eq!(text(Failure::NoWifi), "Check homebrew icons: no Wi-Fi");
}
