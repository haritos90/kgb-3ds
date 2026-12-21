//! Versions read from files, for apps with title version 0.

use std::io;

use crate::firm::search;
use crate::homebrew::Release;
use crate::homebrew::source::How;
use crate::platform::{Entry, Fs};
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

/// One file the table places for an app's title IDs.
struct Source<'a> {
    release: &'a Release,
    path: &'a str,
    entry: Entry,
}

/// Each source's version; unchanged `known` kept.
pub fn scan(fs: &dyn Fs, releases: &[Release], known: &[Sourced], job: &Transfer) -> Vec<Sourced> {
    let files = releases.iter().filter(|release| release.source.how == How::File);
    let present: Vec<Source> = files
        .flat_map(|release| release.source.places.iter().map(move |path| (release, path)))
        .filter_map(|(release, path)| fs.stat(path).ok().map(|entry| Source { release, path, entry }))
        .collect();
    job.add_total(present.len() as u64);
    let mut buffer = vec![0u8; search::CHUNK_BYTES];
    (present.iter())
        .take_while(|_| !job.is_cancelled())
        .inspect(|_| job.add(1))
        .flat_map(|source| read(fs, source, known, &mut buffer))
        .inspect(|sourced| {
            if !sourced.version.is_empty() {
                job.found_one();
            }
        })
        .collect()
}

/// The file's version for each title ID of its app.
fn read(fs: &dyn Fs, source: &Source, known: &[Sourced], buffer: &mut [u8]) -> Vec<Sourced> {
    let Source { release, path, entry } = source;
    let cached = |id: u64| {
        known.iter().find(|old| old.title == id && old.size == entry.size && old.written == entry.mtime).cloned()
    };
    let mut read_once = || -> String {
        let found = fs.open(path).and_then(|mut file| search_file(file.as_mut(), buffer, &release.source.marker));
        found.ok().flatten().unwrap_or_default()
    };
    let mut version = None;
    release
        .ids
        .iter()
        .map(|&title| {
            cached(title).unwrap_or_else(|| Sourced {
                title,
                size: entry.size,
                written: entry.mtime,
                version: version.get_or_insert_with(&mut read_once).clone(),
            })
        })
        .collect()
}

fn search_file(
    file: &mut dyn crate::platform::FileRead,
    buffer: &mut [u8],
    marker: &str,
) -> io::Result<Option<String>> {
    Ok(search::marked_version(file, buffer, &[marker])?.map(|(_, version)| version))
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
    use crate::homebrew::source::Source as Placed;
    use crate::homebrew::standing::Standing;
    use crate::host::HostFs;
    use crate::platform::{Media, Title};
    use crate::state::{Kind, Reach, State};
    use crate::titles::rows::{self, Row};
    use crate::titles::{families, title_type};

    const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
    const PATH: &str = "/_nds/TWiLightMenu/settings.srldr";
    const TEXT_MAX_BYTES: usize = 16;

    fn table() -> Vec<Release> {
        let source = Placed { how: How::File, places: vec![PATH.into()], marker: "v".into() };
        vec![Release { name: "TWiLight Menu++".into(), ids: vec![TWILIGHT], source, ..Release::default() }]
    }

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
        scan(fs, &table(), known, &job.transfer)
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
    fn the_scan_reads_the_table_s_file_and_keeps_unchanged_ones() {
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
