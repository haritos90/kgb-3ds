//! Which copy speaks for an app, and what it tells.

use super::reading::{NEWER, NEWEST, OLDER, Told, number};
use super::*;
use crate::store::Standing::{Ahead, Installed, Update};
use crate::titles::found::Source::{File, Record, Title};

mod walk;

/// A run's title; the run began at `LATE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Titled {
    AsLeft,
    /// Changed, and newer than the run.
    Newer,
    /// Changed, and not known to be newer.
    Older,
    /// By an earlier note: the run's day, but before it.
    Doubtful,
    Anothers,
    Gone,
}

/// The same run's program file, in the tables' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filed {
    AsLeft,
    /// As it was before the run, by undo.
    Back,
    Changed,
    Gone,
}

/// The copy that tells for the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Speaker {
    /// The title, and KGB's record where that tells nothing sure.
    Title,
    /// The title by what is read, as without a note.
    TitleRead,
    /// The file, and KGB's record likewise.
    File,
    /// The file, of a release without a name here.
    FileBack,
    /// Every copy there, as without a note.
    Every,
}

/// Who speaks, by the file's state; no second copy matters.
const SPEAKERS: [(Titled, [Speaker; 4]); 6] = [
    (Titled::AsLeft, [Speaker::Title, Speaker::Title, Speaker::Title, Speaker::Title]),
    (Titled::Newer, [Speaker::TitleRead, Speaker::TitleRead, Speaker::TitleRead, Speaker::TitleRead]),
    (Titled::Older, [Speaker::File, Speaker::FileBack, Speaker::TitleRead, Speaker::TitleRead]),
    (Titled::Doubtful, [Speaker::File, Speaker::FileBack, Speaker::Title, Speaker::Title]),
    (Titled::Anothers, [Speaker::File, Speaker::FileBack, Speaker::Every, Speaker::Every]),
    (Titled::Gone, [Speaker::File, Speaker::FileBack, Speaker::Every, Speaker::Every]),
];

/// The run's release beside the list's v5.3.0, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Noted {
    Older,
    Newest,
    /// The list went back since.
    Newer,
}

/// The noted release, and whether its title is exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    Older,
    NewestExact,
    Newest,
    NewerExact,
    Newer,
}

/// What a title's number tells beside the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Number {
    Newest,
    Older,
    /// Below the package's number, which names no release.
    Lower,
    /// Above it.
    Higher,
    /// Not sure: below the release's name, no package number.
    Below,
    /// Not sure: above it.
    Above,
    /// The noted release's own, no package number.
    Noted,
    Nothing,
}

/// A `.3dsx` tells nothing; a payload tells its version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Program {
    Plain,
    NewestPayload,
    OlderPayload,
}

/// Standing and version, then what tells the version, the standing.
type Says = (Shown, &'static str, Source, Source);

/// A title as KGB left it, by `Kept`.
const TITLE: [(Number, [Says; 5]); 8] = [
    (Number::Newest, [(Installed, "5.3.0", Title, Title); 5]),
    (
        Number::Older,
        [
            (Update, "5.2.0", Title, Title),
            (Installed, "5.2.0", Title, Record),
            (Update, "5.2.0", Title, Title),
            (Ahead, "5.2.0", Title, Record),
            (Update, "5.2.0", Title, Title),
        ],
    ),
    (
        Number::Lower,
        [
            (Update, "v5.2.0", Record, Title),
            (Installed, "v5.3.0", Record, Record),
            (Update, "", Title, Title),
            (Ahead, "v5.4.0", Record, Record),
            (Update, "", Title, Title),
        ],
    ),
    (
        Number::Higher,
        [
            (Installed, "", Title, Title),
            (Installed, "v5.3.0", Record, Title),
            (Installed, "v5.3.0", Record, Title),
            (Ahead, "v5.4.0", Record, Title),
            (Ahead, "v5.4.0", Record, Title),
        ],
    ),
    (Number::Below, RECORDED),
    (Number::Above, RECORDED),
    (
        Number::Noted,
        [
            (Update, "5.2.0", Title, Title),
            (Installed, "5.3.0", Title, Title),
            (Installed, "5.3.0", Title, Title),
            (Ahead, "5.4.0", Title, Title),
            (Ahead, "5.4.0", Title, Title),
        ],
    ),
    (Number::Nothing, RECORDED),
];

/// KGB's record alone, by `Kept`.
const RECORDED: [Says; 5] = [
    (Update, "v5.2.0", Record, Record),
    (Installed, "v5.3.0", Record, Record),
    (Installed, "v5.3.0", Record, Record),
    (Ahead, "v5.4.0", Record, Record),
    (Ahead, "v5.4.0", Record, Record),
];

/// A title not as KGB left it, by `Noted`.
const TITLE_READ: [(Number, [Says; 3]); 8] = [
    (Number::Newest, [(Installed, "5.3.0", Title, Title); 3]),
    (Number::Older, [(Update, "5.2.0", Title, Title); 3]),
    (Number::Lower, [(Update, "", Title, Title); 3]),
    // Every title here came after the release's day.
    (Number::Higher, [(Installed, "", Title, Title); 3]),
    (Number::Below, [(Update, "1.0.0", Title, Title); 3]),
    (Number::Above, [(Installed, "6.0.0", Title, Title); 3]),
    (
        Number::Noted,
        [(Update, "5.2.0", Title, Title), (Installed, "5.3.0", Title, Title), (Ahead, "5.4.0", Title, Title)],
    ),
    (Number::Nothing, [(Installed, "", Title, Title); 3]),
];

/// A file as KGB left it, by `Noted`; then undone.
const FILE: [(Program, [Says; 4]); 3] = [
    (
        Program::Plain,
        [
            (Update, "v5.2.0", Record, Record),
            (Installed, "v5.3.0", Record, Record),
            (Ahead, "v5.4.0", Record, Record),
            (Update, "", Record, Record),
        ],
    ),
    (Program::NewestPayload, [(Installed, "5.3.0", File, File); 4]),
    (
        Program::OlderPayload,
        [
            (Update, "5.2.0", File, File),
            (Installed, "5.2.0", File, Record),
            (Ahead, "5.2.0", File, Record),
            (Update, "5.2.0", File, File),
        ],
    ),
];

/// The cells of `row` in `table`.
fn cells<K: PartialEq + Copy, C>(table: &[(K, C)], row: K) -> &C {
    &table.iter().find(|(own, _)| *own == row).unwrap().1
}

impl From<Says> for Told {
    fn from((standing, version, source, judge): Says) -> Told {
        let version = Some(version).filter(|version| !version.is_empty()).map(Into::into);
        Told { standing, version, source, judge }
    }
}

impl Noted {
    const ALL: [Noted; 3] = [Noted::Older, Noted::Newest, Noted::Newer];

    fn release(self) -> (&'static str, &'static str) {
        [OLDER, NEWEST, NEWER][self as usize]
    }
}

impl Number {
    /// The title's number, and the list's of its package.
    fn beside(self, noted: Noted) -> (u16, Option<u16>) {
        match self {
            Number::Newest => (number(5, 3), Some(number(5, 3))),
            Number::Older => (number(5, 2), Some(number(5, 3))),
            Number::Lower => (number(0, 9), Some(number(1, 0))),
            Number::Higher => (number(1, 1), Some(number(1, 0))),
            Number::Below => (number(1, 0), None),
            Number::Above => (number(6, 0), None),
            Number::Noted => (number(5, 2 + noted as u16), None),
            Number::Nothing => (0, None),
        }
    }
}

impl Program {
    fn version(self) -> Option<&'static str> {
        [None, Some("v5.3.0"), Some("v5.2.0")][self as usize]
    }
}
