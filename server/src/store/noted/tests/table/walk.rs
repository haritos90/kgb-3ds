//! Walks every combination that the tables name.

use super::*;
use crate::firm::FirmFile;
use crate::homebrew::standing::unique_id;
use crate::platform::Title;
use crate::time::DAY_SECONDS;

/// Apps in one reading; many more take longer each.
const AT_ONCE: usize = 16;

/// When the run's title was there, once installed.
const OWN: u64 = LATE + 60;

/// Longer than any run lasts.
const DAYS: u64 = 2 * DAY_SECONDS;

/// One way to be `titled`: its cell, its time now.
struct Way {
    titled: Titled,
    is_exact: bool,
    cell: fn(u16) -> String,
    on: Option<u64>,
}

/// Every way a title of the note may stand.
fn ways() -> Vec<Way> {
    let way = |titled, cell, on| Way { titled, is_exact: false, cell, on };
    let exact = |cell, on| Way { is_exact: true, ..way(Titled::AsLeft, cell, on) };
    let mut ways = vec![
        exact(|own| format!("\t{own}/{OWN}"), Some(OWN)),
        // The same release came once more, without the title.
        exact(|own| format!("\t{own}/{}", LATE - 60), Some(LATE - 60)),
    ];
    ways.extend(kept().into_iter().map(|(cell, on)| way(Titled::AsLeft, cell, on)));
    ways.extend(replaced().into_iter().map(|(cell, on)| way(Titled::Replaced, cell, on)));
    ways.extend(before().into_iter().map(|(cell, on)| way(Titled::Before, cell, on)));
    ways.extend([
        way(Titled::Anothers, |own| format!("\t{own}/{OWN}"), Some(OWN + 60)),
        way(Titled::Anothers, |own| format!("\t{own}/{OWN}"), Some(LATE - DAYS)),
        way(Titled::Anothers, |own| format!("\t{own}/{}/stayed", LATE - DAYS), Some(OWN)),
        way(Titled::Anothers, |own| format!("\t{own}/{OWN}/found"), Some(OWN)),
        way(Titled::Anothers, |_| String::new(), Some(OWN + DAYS)),
        way(Titled::Gone, |own| format!("\t{own}/{OWN}"), None),
        way(Titled::Gone, |own| format!("\t{own}/{}/stayed", LATE - DAYS), None),
        way(Titled::Gone, |_| String::new(), None),
        way(Titled::None, |_| String::new(), None),
    ]);
    ways
}

/// Its cell in the note, and its time now.
type Cell = (fn(u16) -> String, Option<u64>);

/// As KGB left it, by a cell not exact.
fn kept() -> Vec<Cell> {
    vec![
        (|own| format!("\t{own}/{OWN}/late"), Some(OWN)),
        (|own| format!("\t{own}/{}/late", LATE - 60), Some(LATE - 60)),
        (|_| format!("\t/{OWN}"), Some(OWN)),
        (|own| format!("\t{own}/"), Some(OWN)),
        (|own| format!("\t{own}/"), None),
        (|_| String::new(), Some(OWN)),
        (|_| String::new(), None),
    ]
}

/// Another copy, by its number, its time or both.
fn replaced() -> Vec<Cell> {
    vec![
        (|own| format!("\t{own}/{OWN}"), Some(OWN + 60)),
        (|own| format!("\t{own}/{OWN}"), Some(OWN + DAYS)),
        (|own| format!("\t{own}/{OWN}"), Some(LATE - 60)),
        (|own| format!("\t{own}/{OWN}"), Some(LATE - DAYS)),
        (|own| format!("\t{}/{OWN}", own + 1), Some(OWN)),
        (|own| format!("\t{}/{OWN}", own + 1), Some(OWN + 60)),
        (|own| format!("\t{}/{OWN}", own + 1), Some(LATE - DAYS)),
        (|own| format!("\t{}/{OWN}", own + 1), None),
        (|own| format!("\t{own}/{OWN}/late"), Some(OWN + 60)),
        (|own| format!("\t{own}/{OWN}/late"), Some(LATE - 60)),
        (|own| format!("\t{}/{OWN}/late", own + 1), Some(OWN)),
        (|own| format!("\t{}/{OWN}/late", own + 1), Some(LATE - 60)),
        (|_| format!("\t/{OWN}"), Some(OWN + 60)),
        (|_| format!("\t/{OWN}"), Some(LATE - DAYS)),
        (|own| format!("\t{}/", own + 1), Some(OWN)),
        (|own| format!("\t{}/", own + 1), Some(LATE - 60)),
        (|own| format!("\t{}/", own + 1), Some(LATE - DAYS)),
        (|own| format!("\t{}/", own + 1), None),
        (|own| format!("\t{own}/"), Some(OWN + DAYS)),
        (|_| String::new(), Some(OWN + DAYS)),
        // It stayed from an earlier release, then was replaced.
        (|own| format!("\t{own}/{}/stayed", LATE - DAYS), Some(OWN)),
        (|own| format!("\t{own}/{}/stayed", LATE - DAYS), Some(LATE - 60)),
        (|own| format!("\t{}/{}/stayed", own + 1, LATE - DAYS), Some(LATE - DAYS)),
        (|own| format!("\t{own}/{}/found", LATE - 60), Some(OWN)),
        (|own| format!("\t{own}//stayed"), Some(OWN)),
        (|_| "\t//stayed".into(), Some(OWN)),
    ]
}

/// From before the run, or without a time now.
fn before() -> Vec<Cell> {
    vec![
        (|own| format!("\t{own}/{OWN}"), None),
        (|own| format!("\t{own}/{OWN}/late"), None),
        (|_| format!("\t/{OWN}"), None),
        (|own| format!("\t{own}/"), Some(LATE - 60)),
        (|own| format!("\t{own}/"), Some(LATE - DAYS)),
        (|_| String::new(), Some(LATE - 60)),
        (|_| String::new(), Some(LATE - DAYS)),
        (|own| format!("\t{own}/{}/stayed", LATE - DAYS), Some(LATE - DAYS)),
        (|own| format!("\t{own}/{}/found", LATE - 60), Some(LATE - 60)),
        // The clock was set back before the run.
        (|own| format!("\t{own}/{}/stayed", OWN + DAYS), Some(OWN + DAYS)),
        (|own| format!("\t{own}/{}/stayed", LATE - DAYS), None),
        (|own| format!("\t{own}//stayed"), Some(LATE - 60)),
        (|_| "\t//stayed".into(), Some(LATE - 60)),
        (|_| "\t//stayed".into(), None),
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
    /// The run's `.3dsx` beside its payload.
    plain: Option<Filed>,
    second: Second,
}

impl Filed {
    const ALL: [Filed; 5] = [Filed::AsLeft, Filed::LeftBefore, Filed::Back, Filed::Changed, Filed::Gone];

    /// The line of the file at `path` in the note.
    fn line(self, path: &str) -> String {
        let look = match self {
            Filed::AsLeft | Filed::Gone => format!("0/{LATE}"),
            Filed::LeftBefore => format!("9/{LATE}\t\t0/{LATE}\tsame"),
            Filed::Back => format!("9/{LATE}\t\t0/{LATE}"),
            Filed::Changed => format!("9/{LATE}"),
        };
        format!("+\t{path}\t{look}\n")
    }
}

impl Row<'_> {
    fn name(&self) -> String {
        format!("App{:04}", self.at)
    }

    /// The first title, or the second that the list names.
    fn id(&self, is_second: bool) -> u64 {
        PADDLE + ((self.at as u64 * 2 + u64::from(is_second)) << 8)
    }

    /// The run's files, and how each stands.
    fn placed(&self) -> Vec<(String, Filed)> {
        let Place { program, filed, plain, .. } = self.place;
        let of_3ds = |filed| (format!("/3ds/{}.3dsx", self.name()), filed);
        if *program == Program::Plain {
            return vec![of_3ds(*filed)];
        }
        let payload = (format!("/luma/payloads/{}.firm", self.name()), *filed);
        std::iter::once(payload).chain(plain.map(of_3ds)).collect()
    }

    /// The run's files and the second, with their times.
    fn files(&self) -> Vec<(String, u64)> {
        let second = |on| (format!("/3ds/old/{}.3dsx", self.name()), on);
        let second = match self.place.second {
            Second::OlderFile => Some(second(EARLY)),
            Second::NewerFile => Some(second(LATE)),
            _ => None,
        };
        let there = self.placed().into_iter().filter(|(_, filed)| *filed != Filed::Gone);
        there.map(|(path, _)| (path, LATE)).chain(second).collect()
    }

    fn firm(&self) -> Option<Firm> {
        let version = self.place.program.version().filter(|_| self.place.filed != Filed::Gone)?;
        let (path, title, version) = (self.placed().remove(0).0, self.name(), version.into());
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
        let is_there = !matches!(self.way.titled, Titled::Gone | Titled::None);
        is_there.then_some(own).into_iter().chain(second).collect()
    }

    /// The note of its run.
    fn note(&self) -> String {
        let store = if let Origin::Added(store) = &self.place.origin { format!("@{store}") } else { String::new() };
        let (version, released) = self.noted.release();
        let files: String = self.placed().iter().map(|(path, filed)| filed.line(path)).collect();
        let cell = (self.way.cell)(self.number.beside(self.noted).0);
        let title = format!("=\t{:016X}{cell}\n", self.id(false));
        let title = if self.way.titled == Titled::None { String::new() } else { title };
        format!("run\t{store}\t{}\ta\t{version}\t{released}\t{LATE}\n{files}{title}", self.name())
    }

    /// What the tables say.
    fn expected(&self) -> Option<Told> {
        let Row { place, way, number, noted, .. } = *self;
        let kept = match (noted, way.is_exact) {
            (Noted::Older, true) => Kept::OlderExact,
            (Noted::Older, false) => Kept::Older,
            (Noted::Newest, true) => Kept::NewestExact,
            (Noted::Newest, false) => Kept::Newest,
            (Noted::Newer, true) => Kept::NewerExact,
            (Noted::Newer, false) => Kept::Newer,
        };
        let (program, filed) = place.asked();
        let says = match cells(&SPEAKERS, way.titled)[filed as usize] {
            Speaker::Title => cells(&TITLE, number)[kept as usize],
            Speaker::TitleRead if place.second.is_title() => {
                cells(&TITLE_BESIDE, number)[noted as usize][usize::from(place.second == Second::NewerTitle)]
            }
            Speaker::TitleRead => cells(&TITLE_READ, number)[noted as usize],
            Speaker::File => cells(&FILE, program)[noted as usize],
            Speaker::FileBack => cells(&FILE, program)[3],
            Speaker::Every => return self.every().map(Into::into),
        };
        Some(says.into())
    }

    /// What every copy there tells.
    fn every(&self) -> Option<Says> {
        let (Place { origin, second, .. }, (program, filed)) = (self.place, self.place.asked());
        // Any title goes before a file.
        if program != Program::Plain && filed == Filed::Changed && !second.is_title() {
            return Some(*cells(&PAYLOAD, program));
        }
        let table = if self.way.titled == Titled::Anothers { &EVERY_BESIDE_ANOTHERS } else { &EVERY };
        let column = usize::from(!origin.is_signed()) * 2 + usize::from(filed == Filed::Gone);
        cells(table, *second)[column]
    }
}

impl Place {
    /// The run's program that is asked, and how it stands.
    fn asked(&self) -> (Program, Filed) {
        match self.plain {
            Some(plain) if *cells(&ASKED, self.filed) == Asked::Plain => (Program::Plain, plain),
            _ => (self.program, self.filed),
        }
    }

    /// The `ways` walked here.
    fn ways<'a>(&self, ways: &'a [Way]) -> Vec<&'a Way> {
        let first = |titled: Titled| ways.iter().find(move |way| way.titled == titled).unwrap();
        match (self.program, self.plain) {
            (Program::Plain, _) => ways.iter().collect(),
            // One way of each state tells enough of a payload.
            (_, None) => SPEAKERS.map(|(titled, _)| first(titled)).to_vec(),
            (_, Some(_)) => vec![first(Titled::None)],
        }
    }

    /// Whether a title may have `number` here.
    fn may_have(&self, titled: Titled, number: Number) -> bool {
        let is_told = match number {
            Number::Older | Number::Lower | Number::Higher => !self.second.is_title(),
            // Beside two titles one number is not sure.
            Number::BelowOne | Number::AboveOne => self.second.is_title(),
            Number::Newest | Number::Below | Number::Above | Number::Noted | Number::Nothing => true,
        };
        // An added store's file has no package numbers.
        let is_listed = self.origin.is_signed() || number.beside(Noted::Newest).1.is_none();
        // Without the title its number is nowhere.
        let is_there = !matches!(titled, Titled::Gone | Titled::None) || number == Number::Nothing;
        is_told && is_listed && is_there
    }

    /// Every row that may be here.
    fn rows<'a>(&'a self, ways: &'a [Way]) -> Vec<Row<'a>> {
        let mut rows = Vec::new();
        for way in self.ways(ways) {
            for (number, _) in TITLE.iter().filter(|(number, _)| self.may_have(way.titled, *number)) {
                rows.extend(Noted::ALL.map(|noted| Row { at: 0, place: self, way, number: *number, noted }));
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
        let note: String = rows.iter().map(Row::note).collect();
        std::fs::write(card.root.join(&STORE_FILE[1..]), note).unwrap();
        let apps = card.apps_of(&self.origin, &releases, &titles);
        let mut wrong = Vec::new();
        for row in rows {
            let at = releases.iter().position(|release| release.name == row.name()).unwrap();
            let (seen, expected) = (Told::of(&apps, u16::try_from(at).unwrap()), row.expected());
            if seen != expected {
                let Way { titled, on, .. } = row.way;
                let of = format!("{titled:?} {:?} {on:?} {:?} {:?}", row.note().lines().last(), row.number, row.noted);
                wrong.push(format!("{self:?} {of}\n  is  {seen:?}\n  not {expected:?}"));
            }
        }
        wrong
    }
}

/// Every card that is walked.
fn places() -> Vec<Place> {
    let mut places = Vec::new();
    let mut add = |origin: &Origin, program, filed, plain| {
        places.extend(Second::ALL.map(|second| Place { origin: origin.clone(), program, filed, plain, second }));
    };
    for filed in Filed::ALL {
        origins().iter().for_each(|origin| add(origin, Program::Plain, filed, None));
        // An added store reads no payload's version.
        for program in [Program::NewestPayload, Program::OlderPayload] {
            add(&Origin::Table, program, filed, None);
            Filed::ALL.iter().for_each(|plain| add(&Origin::Table, program, filed, Some(*plain)));
        }
    }
    places
}

#[test]
fn every_combination_ends_as_the_tables_say() {
    let (mut wrong, mut walked, ways) = (Vec::new(), 0, ways());
    for place in places() {
        let rows = place.rows(&ways);
        walked += rows.len();
        let card = Place::card(&rows);
        wrong.extend(rows.chunks(AT_ONCE).flat_map(|rows| place.walk(&card, rows)));
    }
    let first = wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "{} of {walked} rows end otherwise:\n{first}", wrong.len());
}
