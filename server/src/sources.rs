//! Versions read from files, for apps with title version 0.

use std::io;

use crate::firm::search;
use crate::homebrew::known;
use crate::platform::Fs;
use crate::state::Transfer;
use crate::titles::Family;
use crate::version::Version;

/// A version read from an app's file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sourced {
    pub title: u64,
    pub size: u64,
    /// Seconds since 1970, when the card tells.
    pub written: Option<u64>,
    /// Such as `v27.25.1`; empty when the file has none.
    pub version: String,
}

/// TWiLight Menu++'s version from its file; unchanged `old` kept.
pub fn scan(fs: &dyn Fs, old: &[Sourced], job: &Transfer) -> Vec<Sourced> {
    let (path, marker) = known::TWILIGHT_VERSION;
    let Ok(entry) = fs.stat(path) else { return Vec::new() };
    job.add_total(1);
    if job.is_cancelled() {
        return Vec::new();
    }
    job.add(1);
    let title = known::TWILIGHT_TITLE;
    let is_same = |old: &&Sourced| old.title == title && old.size == entry.size && old.written == entry.mtime;
    let sourced = old.iter().find(is_same).cloned().unwrap_or_else(|| {
        let version = read(fs, path, marker).ok().flatten().unwrap_or_default();
        Sourced { title, size: entry.size, written: entry.mtime, version }
    });
    if !sourced.version.is_empty() {
        job.found_one();
    }
    vec![sourced]
}

/// The first version after `marker` in the file at `path`.
fn read(fs: &dyn Fs, path: &str, marker: &str) -> io::Result<Option<String>> {
    let mut buffer = vec![0u8; search::CHUNK_BYTES];
    let found = search::marked_version(fs.open(path)?.as_mut(), &mut buffer, &[marker])?;
    Ok(found.map(|(_, version)| version))
}

/// Gives each family its version from `sourced`.
pub fn apply(families: &mut [Family], sourced: &[Sourced]) {
    for family in families {
        let found = sourced.iter().find(|found| found.title == family.id);
        family.file_version = found.and_then(|found| Version::parse(&found.version));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::config::{Order, Settings};
    use crate::homebrew::Release;
    use crate::homebrew::known::TWILIGHT_TITLE as TWILIGHT;
    use crate::homebrew::standing::Standing;
    use crate::host::HostFs;
    use crate::platform::{Media, Title};
    use crate::state::{Kind, Reach, State};
    use crate::titles::rows::{self, Row};
    use crate::titles::{known_families as families, title_type};

    const PATH: &str = "/_nds/TWiLightMenu/settings.srldr";
    const TEXT_MAX_BYTES: usize = 16;

    /// Binary filler with `text` at `at`.
    fn placed(size: usize, at: usize, text: &[u8]) -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8 | 0x80).collect();
        bytes[at..at + text.len()].copy_from_slice(text);
        bytes
    }

    fn card(name: &str, bytes: &[u8]) -> HostFs {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("_nds/TWiLightMenu")).unwrap();
        std::fs::write(root.join("_nds/TWiLightMenu/settings.srldr"), bytes).unwrap();
        HostFs::new(root).unwrap()
    }

    fn scanned(fs: &HostFs, known: &[Sourced]) -> Vec<Sourced> {
        let job = State::new(Settings::default()).begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
        scan(fs, known, &job.transfer)
    }

    fn version_in(name: &str, bytes: &[u8], chunk: usize) -> Option<String> {
        let fs = card(name, bytes);
        let mut file = fs.open(PATH).unwrap();
        search::marked_version(file.as_mut(), &mut vec![0u8; chunk], &["v"]).unwrap().map(|(_, version)| version)
    }

    #[test]
    fn the_first_version_among_binary_bytes_is_found() {
        let bytes = placed(5000, 3000, b"\0v27.25.1\0\x80more v1.2.3");
        assert_eq!(version_in("sources-unit-first", &bytes, 1024).as_deref(), Some("v27.25.1"));
        for at in [1024 - 9, 1024 - 3, 1024 - 1, 1024, 2048 - TEXT_MAX_BYTES] {
            let bytes = placed(4096, at, b"v27.25.1\0");
            assert_eq!(version_in("sources-unit-first", &bytes, 1024).as_deref(), Some("v27.25.1"), "{at}");
        }
        assert_eq!(version_in("sources-unit-first", &placed(600, 592, b"v27.25.1"), 1024).as_deref(), Some("v27.25.1"));
    }

    #[test]
    fn text_without_three_numbers_is_skipped() {
        let bytes = placed(3000, 100, b"v1.2 v7 vfoo v3..4 v5.6.7\0");
        assert_eq!(version_in("sources-unit-skipped", &bytes, 1024).as_deref(), Some("v5.6.7"));
        assert_eq!(version_in("sources-unit-skipped", &placed(3000, 100, b"v1.2 v7"), 1024), None);
    }

    #[test]
    fn the_scan_reads_the_apps_file_and_keeps_an_unchanged_one() {
        let fs = card("sources-unit", &placed(4000, 700, b"v27.25.1\0"));
        let found = scanned(&fs, &[]);
        let shown = |found: &[Sourced]| found.iter().map(|one| (one.title, one.version.clone())).collect::<Vec<_>>();
        assert_eq!(shown(&found), [(TWILIGHT, "v27.25.1".to_string())]);
        assert!(found[0].size == 4000 && found[0].written.is_some());
        let marked = vec![Sourced { version: "v9.9.9".into(), ..found[0].clone() }];
        assert_eq!(scanned(&fs, &marked), marked);
        let grown = vec![Sourced { size: 1, ..marked[0].clone() }];
        assert_eq!(scanned(&fs, &grown), found);
        let bare = card("sources-unit-bare", b"no version here");
        assert_eq!(scanned(&bare, &[])[0].version, "");
        let none = HostFs::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sources-unit-none")).unwrap();
        assert!(scanned(&none, &[]).is_empty());
    }

    #[test]
    fn a_family_takes_its_file_s_version_and_stands_against_the_table() {
        let title = Title { id: TWILIGHT, media: Some(Media::Nand), size: 1, ..Title::default() };
        let release = |version: &str| Release {
            name: "TWiLight Menu++".into(),
            version: version.into(),
            released: "2026-10-13".into(),
            ids: vec![TWILIGHT],
            ..Release::default()
        };
        let sourced = [Sourced { title: TWILIGHT, version: "v27.25.1".into(), ..Sourced::default() }];
        let standing = |latest: &str| {
            let mut listed = families(vec![title.clone()]);
            apply(&mut listed, &sourced);
            let found = rows::rows(listed, Vec::new(), &[], &[], &[release(latest)], Order::default());
            found.into_iter().find_map(|row| match row {
                Row::Title { family, news } => {
                    Some((title_type::installed_version(&family).map(|found| found.to_string()), news.standing))
                }
                _ => None,
            })
        };
        assert_eq!(standing("v27.25.1"), Some((Some("27.25.1".into()), Standing::Current)));
        assert_eq!(standing("v27.26.0"), Some((Some("27.25.1".into()), Standing::Outdated)));
        let mut unread = families(vec![title]);
        apply(&mut unread, &[]);
        assert_eq!(unread[0].file_version, None);
    }
}
