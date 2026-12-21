//! Homebrew releases from Universal-DB, as kept on the card.

pub mod check;
pub mod fetch;
pub mod games;
pub mod latest;
pub mod patch;
pub mod response;
pub mod schedule;
pub mod source;
pub mod standing;
pub mod unpack;
pub mod update;

use std::fmt::{self, Write};

use self::games::Games;
use self::source::{How, Source};
use crate::card::read_capped;
use crate::platform::Fs;
use crate::storage::RELEASES_FILE;

/// Most bytes of the list.
pub const MAX_TABLE_BYTES: usize = 1 << 20;
const CHECKED: &str = "checked";
pub(crate) const HEADER: &str = "name\tversion\treleased\tids\tfiles\ttitle\tabout\thow\tplaces\tmarker\tgames\tsaves";
/// Where the games column sits in a row.
const GAMES_AT: usize = 10;
/// Joins lists; FAT forbids it in names.
const SEPARATOR: char = '|';
const SHA256_HEX_DIGITS: usize = 64;

/// Whether `text` is a SHA-256 in hex, in either case.
fn is_sha256_hex(text: &str) -> bool {
    text.len() == SHA256_HEX_DIGITS && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// One app's newest release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    pub name: String,
    /// As published, such as `v5.3.0`.
    pub version: String,
    /// `YYYY-MM-DD`.
    pub released: String,
    /// Unique IDs, or full title IDs above 32 bits.
    pub ids: Vec<u64>,
    /// Names of its `.3dsx` and `.firm` files.
    pub files: Vec<String>,
    /// Shown instead of `name` when it differs; empty otherwise.
    pub title: String,
    /// One line about the app; empty when unknown.
    pub about: String,
    /// Where its installed version lives.
    pub source: Source,
    /// Where a launcher keeps games; empty for other apps.
    pub games: Games,
}

/// The list and when it was fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Releases {
    /// Seconds since 1970; 0 when never checked.
    pub checked: u64,
    pub releases: Vec<Release>,
}

impl Releases {
    /// Unreadable rows are skipped; an unknown layout reads as empty.
    pub fn parse(text: &str) -> Releases {
        let mut lines = text.lines();
        let checked = lines.next().and_then(checked_line);
        match (checked, lines.next()) {
            (Some(checked), Some(HEADER)) => Releases { checked, releases: lines.filter_map(Release::parse).collect() },
            _ => Releases::default(),
        }
    }

    /// When `text`'s list was fetched; the first line is enough.
    pub fn checked_in(text: &str) -> u64 {
        text.lines().next().and_then(checked_line).unwrap_or(0)
    }

    /// The launchers' games; other rows are not parsed.
    pub fn launchers(text: &str) -> Vec<Games> {
        let mut lines = text.lines();
        let is_table = lines.next().and_then(checked_line).is_some() && lines.next() == Some(HEADER);
        let games = lines.filter_map(|line| {
            let mut fields = line.split('\t').skip(GAMES_AT);
            let (games, saves) = (fields.next()?, fields.next().unwrap_or_default());
            (!games.is_empty() && fields.next().is_none()).then(|| Games::parse(games, saves))
        });
        if is_table { games.collect() } else { Vec::new() }
    }

    /// The list kept on the card; empty when unreadable.
    pub fn read_kept(fs: &dyn Fs) -> String {
        let bytes = read_capped(fs, RELEASES_FILE, MAX_TABLE_BYTES as u64).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn serialize(&self) -> String {
        let rows = fmt::from_fn(|formatter| {
            self.releases.iter().try_for_each(|release| writeln!(formatter, "{}", release.row()))
        });
        format!("{CHECKED}\t{}\n{HEADER}\n{rows}", self.checked)
    }
}

impl Release {
    fn parse(line: &str) -> Option<Release> {
        let mut fields = line.split('\t');
        let [name, version, released, ids, files] = [(); 5].map(|()| fields.next());
        let [title, about, how, places, marker, games, saves] = [(); 7].map(|()| fields.next().unwrap_or_default());
        if fields.next().is_some() {
            return None;
        }
        let source =
            Source { how: How::parse(how), places: split(places).map(String::from).collect(), marker: marker.into() };
        let games = Games::parse(games, saves);
        let ids = split(ids?).map(|id| u64::from_str_radix(id, 16).ok()).collect::<Option<Vec<_>>>()?;
        let files = split(files?).map(String::from).collect();
        let text = String::from;
        Some(Release {
            name: text(name?),
            version: text(version?),
            released: text(released?),
            ids,
            files,
            title: text(title),
            about: text(about),
            source,
            games,
        })
    }

    /// The title when there is one, else the name.
    pub fn title(&self) -> &str {
        Some(self.title.as_str()).filter(|title| !title.is_empty()).unwrap_or(&self.name)
    }

    fn row(&self) -> impl fmt::Display + '_ {
        let ids = listed(&self.ids, |id, formatter| write!(formatter, "{id:X}"));
        let files = listed(&self.files, |file, formatter| write!(formatter, "{}", clean(file)));
        let (name, version, released) = (clean(&self.name), clean(&self.version), clean(&self.released));
        let (title, about) = (clean(&self.title), clean(&self.about));
        let places = listed(&self.source.places, |place, formatter| write!(formatter, "{}", clean(place)));
        let (how, marker) = (self.source.how.text(), clean(&self.source.marker));
        let (games, saves) = (self.games.folders_field(), &self.games.saves);
        fmt::from_fn(move |formatter| {
            write!(
                formatter,
                "{name}\t{version}\t{released}\t{ids}\t{files}\t{title}\t{about}\t{how}\t{places}\t{marker}"
            )?;
            write!(formatter, "\t{games}\t{saves}")
        })
    }
}

/// `items` shown by `show`, joined by `SEPARATOR`.
fn listed<T>(items: &[T], show: impl Fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result) -> impl fmt::Display {
    fmt::from_fn(move |formatter| {
        items.iter().enumerate().try_for_each(|(i, item)| {
            if i > 0 {
                formatter.write_char(SEPARATOR)?;
            }
            show(item, formatter)
        })
    })
}

fn checked_line(line: &str) -> Option<u64> {
    line.strip_prefix(CHECKED)?.strip_prefix('\t')?.parse().ok()
}

fn split(field: &str) -> impl Iterator<Item = &str> {
    field.split(SEPARATOR).filter(|part| !part.is_empty())
}

/// Tabs, breaks and `|` become spaces.
fn clean(text: &str) -> impl fmt::Display {
    fmt::from_fn(move |formatter| {
        let mut parts = text
            .split(|character: char| character.is_control() || character == SEPARATOR)
            .filter(|part| !part.is_empty());
        parts.next().map_or(Ok(()), |first| formatter.write_str(first))?;
        parts.try_for_each(|part| write!(formatter, " {part}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkpoint() -> Release {
        Release {
            name: "Checkpoint".into(),
            version: "v5.3.0".into(),
            released: "2026-10-13".into(),
            ids: vec![0xB_CFFF],
            files: vec!["Checkpoint.3dsx".into()],
            ..Release::default()
        }
    }

    #[test]
    fn a_list_reads_back_as_written() {
        let ftpd = Release {
            ids: vec![0xB_EEF5],
            files: vec!["ftpd.3dsx".into(), "ftpd-classic.3dsx".into()],
            ..checkpoint()
        };
        let none = Release { name: "Luma3DS".into(), ids: Vec::new(), files: Vec::new(), ..checkpoint() };
        let list = Releases { checked: 1_795_700_000, releases: vec![checkpoint(), ftpd, none] };
        assert_eq!(Releases::parse(&list.serialize()), list);
    }

    #[test]
    fn breaks_inside_fields_are_flattened() {
        let odd = Release { name: "Two\tWords\nHere".into(), files: vec!["a|b.3dsx".into()], ..checkpoint() };
        let back = Releases::parse(&Releases { checked: 1, releases: vec![odd] }.serialize());
        assert_eq!(back.releases[0].name, "Two Words Here");
        assert_eq!(back.releases[0].files, ["a b.3dsx"]);
    }

    #[test]
    fn damage_reads_as_little_as_possible() {
        assert_eq!(Releases::parse(""), Releases::default());
        assert_eq!(Releases::parse("checked\tsoon\nname"), Releases::default());
        let text =
            format!("checked\t5\n{HEADER}\nshort row\nCheckpoint\tv1\t2026-01-01\tZZ\t\nok\tv2\t2026-01-02\t1A\t");
        let read = Releases::parse(&text);
        assert_eq!(read.checked, 5);
        assert_eq!(read.releases.len(), 1);
        assert_eq!(read.releases[0].ids, [0x1A]);
    }

    #[test]
    fn the_tools_table_reads_back_as_written() {
        let text = include_str!("../../tools/fixtures/sample.tsv");
        let list = Releases::parse(text);
        assert_eq!(list.serialize(), text);
        assert_eq!(list.checked, 1_795_700_000);
        let names: Vec<&str> = list.releases.iter().map(|release| release.name.as_str()).collect();
        assert_eq!(names, ["", "Bad month", "Checkpoint", "Multi-Pastéis \"Framework\" 😀", "Odd date", "Żappka3DS"]);
        let about = "Fast and simple save manager. With \"quotes\" and \\ backslashes.";
        assert_eq!(list.releases[2], Release { ids: vec![773_632], about: about.into(), ..checkpoint() });
        let multi = &list.releases[3];
        assert_eq!((multi.version.as_str(), multi.released.as_str()), ("v2.0 beta", "2026-09-07"));
        assert_eq!(
            (multi.ids.as_slice(), multi.files.as_slice()),
            (&[18_331, u64::from(u32::MAX)][..], &["Multi-Pastéis.3DSX".to_string()][..])
        );
    }

    #[test]
    fn the_title_and_line_about_the_app_read_back() {
        let luma = Release { title: "Luma3DS CFW".into(), about: "Custom firmware".into(), ..checkpoint() };
        let list = Releases { checked: 1, releases: vec![luma.clone(), checkpoint()] };
        assert!(list.serialize().contains("\tLuma3DS CFW\tCustom firmware\t\t\t\t\t\n"));
        assert_eq!(Releases::parse(&list.serialize()), list);
        assert_eq!((luma.title(), checkpoint().title()), ("Luma3DS CFW", "Checkpoint"));
    }

    #[test]
    fn where_the_version_lives_reads_back() {
        let source = Source {
            how: How::Firm,
            places: vec!["/luma/payloads/*.firm".into(), "/boot.firm".into()],
            marker: "GodMode9 v".into(),
        };
        let gm9 = Release { name: "GodMode9".into(), source, ..checkpoint() };
        let list = Releases { checked: 1, releases: vec![gm9.clone(), checkpoint()] };
        assert!(list.serialize().contains("\tfirm\t/luma/payloads/*.firm|/boot.firm\tGodMode9 v\t\t\n"));
        assert_eq!(Releases::parse(&list.serialize()), list);
        assert_eq!(Releases::parse(&list.serialize()).releases[1].source, Source::default());
    }

    #[test]
    fn a_row_with_too_many_columns_is_skipped() {
        let text = format!("checked\t9\n{HEADER}\na\tv1{}\textra\nb\tv1{}\n", "\t".repeat(10), "\t".repeat(10));
        let names: Vec<_> = Releases::parse(&text).releases.into_iter().map(|release| release.name).collect();
        assert_eq!(names, ["b"]);
    }

    #[test]
    fn a_launchers_games_read_back_and_alone() {
        let games = Games::parse("gba:/gba:/3ds/open_agb_firm/lastdir.txt", "/saves:/config.ini:[general]on:true");
        let agb = Release { name: "open_agb_firm".into(), games: games.clone(), ..checkpoint() };
        let list = Releases { checked: 1, releases: vec![checkpoint(), agb] };
        let text = list.serialize();
        assert!(text.contains("\tgba:/gba:/3ds/open_agb_firm/lastdir.txt\t/saves:/config.ini:[general]on:true\n"));
        assert_eq!(Releases::parse(&text), list);
        assert_eq!(Releases::launchers(&text), [games]);
        assert!(Releases::launchers(&text.replace(HEADER, "name")).is_empty());
    }

    #[test]
    fn a_full_title_id_reads_back_as_written() {
        let twilight = Release { name: "TWiLight Menu++".into(), ids: vec![0x0004_8004_5352_4C41], ..checkpoint() };
        let list = Releases { checked: 1, releases: vec![twilight] };
        assert!(list.serialize().contains("\t4800453524C41\t"));
        assert_eq!(Releases::parse(&list.serialize()), list);
    }

    #[test]
    fn the_first_line_gives_the_time() {
        let list = Releases { checked: 1_795_700_000, releases: vec![checkpoint()] };
        assert_eq!(Releases::checked_in(&list.serialize()), 1_795_700_000);
        assert_eq!(Releases::checked_in("checked\t12\nname"), 12);
        assert_eq!(Releases::checked_in("checked\t12"), 12);
        assert_eq!(Releases::checked_in("checked\tsoon\n"), 0);
        assert_eq!(Releases::checked_in(""), 0);
    }
}
