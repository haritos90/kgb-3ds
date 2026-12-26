//! Walks every combination that the tables name.

use super::*;
use crate::firm::FirmFile;
use crate::homebrew::standing::unique_id;
use crate::platform::Title;
use crate::time::DAY_SECONDS;

/// A copy that no run installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Second {
    None,
    OlderFile,
    NewerFile,
    OlderTitle,
    NewerTitle,
}

impl Second {
    const ALL: [Second; 5] =
        [Second::None, Second::OlderFile, Second::NewerFile, Second::OlderTitle, Second::NewerTitle];

    fn is_title(self) -> bool {
        matches!(self, Second::OlderTitle | Second::NewerTitle)
    }
}

/// Apps in one reading; many more take longer each.
const AT_ONCE: usize = 16;

/// When the run's title was there, once installed.
const OWN: u64 = LATE + 60;

/// One way to be `titled`: its cell, its time now.
struct Way {
    titled: Titled,
    is_exact: bool,
    cell: fn(u16) -> String,
    on: Option<u64>,
}

/// Every way a title of the note may stand.
fn ways() -> Vec<Way> {
    const DAYS: u64 = 2 * DAY_SECONDS;
    let exact: fn(u16) -> String = |own| format!("\t{own}/{OWN}");
    let exact_other: fn(u16) -> String = |own| format!("\t{}/{OWN}", own + 1);
    let late: fn(u16) -> String = |own| format!("\t{own}/{OWN}/late");
    let undated: fn(u16) -> String = |own| format!("\t{own}/");
    let undated_other: fn(u16) -> String = |own| format!("\t{}/", own + 1);
    let blank: fn(u16) -> String = |_| String::new();
    let left: fn(u16) -> String = |_| "\t/0".into();
    let way = |titled, cell, on| Way { titled, is_exact: false, cell, on };
    vec![
        Way { is_exact: true, ..way(Titled::AsLeft, exact, Some(OWN)) },
        way(Titled::AsLeft, late, Some(OWN)),
        way(Titled::AsLeft, undated, Some(OWN)),
        way(Titled::AsLeft, undated, None),
        way(Titled::AsLeft, blank, Some(OWN)),
        way(Titled::AsLeft, blank, None),
        way(Titled::Newer, exact, Some(OWN + 60)),
        way(Titled::Newer, exact, Some(OWN + DAYS)),
        way(Titled::Newer, exact_other, Some(OWN)),
        way(Titled::Newer, late, Some(OWN + 60)),
        way(Titled::Newer, undated_other, Some(OWN)),
        way(Titled::Newer, undated_other, None),
        way(Titled::Newer, undated, Some(OWN + DAYS)),
        way(Titled::Newer, blank, Some(OWN + DAYS)),
        // It stayed from an earlier release, then was replaced.
        way(Titled::Newer, left, Some(OWN)),
        way(Titled::Older, exact, Some(LATE - 60)),
        // Its time was read once, and cannot be now.
        way(Titled::Older, exact, None),
        way(Titled::Older, exact, Some(LATE - DAYS)),
        way(Titled::Older, late, Some(LATE - 60)),
        way(Titled::Older, undated, Some(LATE - DAYS)),
        way(Titled::Older, blank, Some(LATE - DAYS)),
        way(Titled::Older, left, Some(LATE - 60)),
        way(Titled::Older, left, Some(LATE - DAYS)),
        way(Titled::Older, left, None),
        way(Titled::Doubtful, blank, Some(LATE - 60)),
        way(Titled::Doubtful, undated, Some(LATE - 60)),
        way(Titled::Anothers, exact, Some(OWN + 60)),
        way(Titled::Anothers, exact, Some(LATE - DAYS)),
        way(Titled::Anothers, blank, Some(OWN + DAYS)),
        way(Titled::Gone, exact, None),
        way(Titled::Gone, blank, None),
    ]
}

/// One app: what is noted of it, what is there.
struct Row<'a> {
    /// Its number, in its name and in its title's ID.
    at: usize,
    place: &'a Place,
    way: &'a Way,
    number: Number,
    noted: Noted,
}

/// What stands on one card beside each app's title.
#[derive(Debug)]
struct Place {
    origin: Origin,
    program: Program,
    filed: Filed,
    second: Second,
}

impl Row<'_> {
    fn name(&self) -> String {
        format!("App{:04}", self.at)
    }

    /// The first title, or the second that the list names.
    fn id(&self, is_second: bool) -> u64 {
        PADDLE + ((self.at as u64 * 2 + u64::from(is_second)) << 8)
    }

    fn file(&self) -> String {
        if self.place.program == Program::Plain {
            format!("/3ds/{}.3dsx", self.name())
        } else {
            format!("/luma/payloads/{}.firm", self.name())
        }
    }

    /// Its own file and the second, with their times.
    fn files(&self) -> Vec<(String, u64)> {
        let second = |on| (format!("/3ds/old/{}.3dsx", self.name()), on);
        let second = match self.place.second {
            Second::OlderFile => Some(second(EARLY)),
            Second::NewerFile => Some(second(LATE)),
            _ => None,
        };
        (self.place.filed != Filed::Gone).then(|| (self.file(), LATE)).into_iter().chain(second).collect()
    }

    fn firm(&self) -> Option<Firm> {
        let version = self.place.program.version().filter(|_| self.place.filed != Filed::Gone)?;
        let (path, title, version) = (self.file(), self.name(), version.into());
        Some(Firm::File(FirmFile { path, title, version, ..FirmFile::default() }))
    }

    /// The app, and the other whose title it may be.
    fn releases(&self) -> Vec<Release> {
        let (_, packed) = self.number.beside(self.noted);
        let ids: Vec<u64> = [false, true]
            .into_iter()
            .take(1 + usize::from(self.place.second.is_title()))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|is_second| u64::from(unique_id(self.id(is_second))))
            .collect();
        let of = |name: String| Release { ids: ids.clone(), packed, ..app(&name, NEWEST.0, NEWEST.1) };
        let other = (self.way.titled == Titled::Anothers).then(|| of(format!("Lumen{:04}", self.at)));
        std::iter::once(of(self.name())).chain(other).collect()
    }

    fn titles(&self) -> Vec<Title> {
        let title = |id, name, version, on| Title { id, name, installed: on, ..paddle(version) };
        let name = if self.way.titled == Titled::Anothers { format!("Lumen{:04}", self.at) } else { self.name() };
        let own = title(self.id(false), name, self.number.beside(self.noted).0, self.way.on);
        let second = |minor, on| title(self.id(true), self.name(), number(5, minor), Some(on));
        let second = match self.place.second {
            Second::OlderTitle => Some(second(2, EARLY)),
            Second::NewerTitle => Some(second(3, OWN + DAY_SECONDS)),
            _ => None,
        };
        (self.way.titled != Titled::Gone).then_some(own).into_iter().chain(second).collect()
    }

    /// The note of its run.
    fn note(&self) -> String {
        let store = if let Origin::Added(store) = &self.place.origin { format!("@{store}") } else { String::new() };
        let (version, released) = self.noted.release();
        let look = match self.place.filed {
            Filed::AsLeft | Filed::Gone => format!("0/{LATE}"),
            Filed::Back => format!("9/{LATE}\t\t0/{LATE}"),
            Filed::Changed => format!("9/{LATE}"),
        };
        let run = format!("run\t{store}\t{}\ta\t{version}\t{released}\t{LATE}\n", self.name());
        let cell = (self.way.cell)(self.number.beside(self.noted).0);
        let title = format!("=\t{:016X}{cell}\n", self.id(false));
        let title = if self.place.program == Program::Plain { title } else { String::new() };
        format!("{run}+\t{}\t{look}\n{title}", self.file())
    }

    /// What the tables say; `unnoted` is seen without the note.
    fn expected(&self, unnoted: Option<&Told>) -> Option<Told> {
        let Row { place, way, number, noted, .. } = *self;
        let kept = match (noted, way.is_exact) {
            (Noted::Older, _) => Kept::Older,
            (Noted::Newest, true) => Kept::NewestExact,
            (Noted::Newest, false) => Kept::Newest,
            (Noted::Newer, true) => Kept::NewerExact,
            (Noted::Newer, false) => Kept::Newer,
        };
        // One more title counts too where none is KGB's.
        let is_shared = place.second.is_title() && (number, noted) != (Number::Noted, Noted::Newer);
        match cells(&SPEAKERS, way.titled)[place.filed as usize] {
            Speaker::Title => Some(cells(&TITLE, number)[kept as usize].into()),
            Speaker::TitleRead if !is_shared => Some(cells(&TITLE_READ, number)[noted as usize].into()),
            Speaker::File => Some(cells(&FILE, place.program)[noted as usize].into()),
            Speaker::FileBack => Some(cells(&FILE, place.program)[3].into()),
            Speaker::TitleRead | Speaker::Every => unnoted.cloned(),
        }
    }
}

impl Place {
    /// Every row that may be here.
    fn rows<'a>(&'a self, ways: &'a [Way]) -> Vec<Row<'a>> {
        // No list has a payload with a title.
        let is_of_file = |way: &&Way| self.program == Program::Plain || way.titled == Titled::Gone;
        // An added store's file has no package numbers.
        let is_possible = |number: Number| {
            let has_packed = number.beside(Noted::Newest).1.is_some();
            // Beside two titles one number is not sure.
            let is_of_one = matches!(number, Number::Older | Number::Lower | Number::Higher);
            (self.origin.is_signed() || !has_packed) && !(is_of_one && self.second.is_title())
        };
        // Without the title its number is nowhere.
        let is_told = |way: &Way, number| way.titled != Titled::Gone || number == Number::Nothing;
        let mut rows = Vec::new();
        for way in ways.iter().filter(is_of_file) {
            for number in TITLE
                .map(|(number, _)| number)
                .into_iter()
                .filter(|number| is_possible(*number) && is_told(way, *number))
            {
                rows.extend(Noted::ALL.map(|noted| Row { at: 0, place: self, way, number, noted }));
            }
        }
        rows.iter_mut().enumerate().for_each(|(at, row)| row.at = at % AT_ONCE);
        rows
    }

    /// The card that every reading of `rows` finds.
    fn card(rows: &[Row]) -> Card {
        let rows = &rows[..rows.len().min(AT_ONCE)];
        let files: Vec<(String, u64)> = rows.iter().flat_map(Row::files).collect();
        let files: Vec<(&str, u64)> = files.iter().map(|(path, on)| (path.as_str(), *on)).collect();
        let mut card = Card::new("table", &files);
        card.files.retain(|file| paths::has_extension(&file.path, &["3dsx"]));
        card.firms = rows.iter().filter_map(Row::firm).collect();
        card
    }

    /// Reads `rows` at once; names those that end otherwise.
    fn walk(&self, card: &Card, rows: &[Row]) -> Vec<String> {
        let releases: Vec<Release> = rows.iter().flat_map(Row::releases).collect();
        let titles: Vec<Title> = rows.iter().flat_map(Row::titles).collect();
        let seen = |note: String| {
            std::fs::write(card.root.join(&STORE_FILE[1..]), note).unwrap();
            let apps = card.apps_of(&self.origin, &releases, &titles);
            let of = |row: &Row| {
                let at = releases.iter().position(|release| release.name == row.name())?;
                Told::of(&apps, u16::try_from(at).unwrap())
            };
            rows.iter().map(of).collect::<Vec<Option<Told>>>()
        };
        let (unnoted, noted) = (seen(String::new()), seen(rows.iter().map(Row::note).collect()));
        let mut wrong = Vec::new();
        for ((row, unnoted), seen) in rows.iter().zip(&unnoted).zip(noted) {
            let expected = row.expected(unnoted.as_ref());
            if seen != expected {
                let Way { titled, on, .. } = row.way;
                let of = format!("{titled:?} {:?} {on:?} {:?} {:?}", row.note().lines().last(), row.number, row.noted);
                wrong.push(format!("{self:?} {of}\n  is  {seen:?}\n  not {expected:?}"));
            }
        }
        wrong
    }
}

#[test]
fn every_combination_ends_as_the_tables_say() {
    let (mut wrong, mut walked, ways) = (Vec::new(), 0, ways());
    for origin in origins() {
        for program in [Program::Plain, Program::NewestPayload, Program::OlderPayload] {
            // An added store reads no payload's version.
            if program != Program::Plain && !origin.is_signed() {
                continue;
            }
            for filed in [Filed::AsLeft, Filed::Back, Filed::Changed, Filed::Gone] {
                for second in Second::ALL {
                    let place = Place { origin: origin.clone(), program, filed, second };
                    let rows = place.rows(&ways);
                    walked += rows.len();
                    let card = Place::card(&rows);
                    wrong.extend(rows.chunks(AT_ONCE).flat_map(|rows| place.walk(&card, rows)));
                }
            }
        }
    }
    let first = wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "{} of {walked} rows end otherwise:\n{first}", wrong.len());
}
