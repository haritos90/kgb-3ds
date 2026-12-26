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
    /// Another copy of the app's title, whenever it came.
    Replaced,
    /// Not known to be the run's, nor to be newer.
    Before,
    Anothers,
    Gone,
    /// The run placed files alone.
    None,
}

/// The same run's program file, in the tables' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filed {
    AsLeft,
    /// As the same release left it before, by undo.
    LeftBefore,
    /// As the release before left it, by undo.
    Back,
    Changed,
    Gone,
}

/// A copy that no run installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Second {
    None,
    OlderFile,
    NewerFile,
    OlderTitle,
    NewerTitle,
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
const SPEAKERS: [(Titled, [Speaker; 5]); 6] = [
    (Titled::AsLeft, [Speaker::Title, Speaker::Title, Speaker::Title, Speaker::Title, Speaker::Title]),
    (
        Titled::Replaced,
        [Speaker::TitleRead, Speaker::TitleRead, Speaker::TitleRead, Speaker::TitleRead, Speaker::TitleRead],
    ),
    (Titled::Before, [Speaker::File, Speaker::File, Speaker::FileBack, Speaker::TitleRead, Speaker::TitleRead]),
    (Titled::Anothers, [Speaker::File, Speaker::File, Speaker::FileBack, Speaker::Every, Speaker::Every]),
    (Titled::Gone, [Speaker::File, Speaker::File, Speaker::FileBack, Speaker::Every, Speaker::Every]),
    (Titled::None, [Speaker::File, Speaker::File, Speaker::FileBack, Speaker::Every, Speaker::Every]),
];

/// Which is asked, of one run's payload and `.3dsx`.
const ASKED: [(Filed, Asked); 5] = [
    (Filed::AsLeft, Asked::Payload),
    (Filed::LeftBefore, Asked::Payload),
    (Filed::Back, Asked::Payload),
    (Filed::Changed, Asked::Payload),
    (Filed::Gone, Asked::Plain),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// It tells its version, changed or not.
    Payload,
    Plain,
}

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
    OlderExact,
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
    /// The same two, for the package is one of two.
    BelowOne,
    AboveOne,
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
const TITLE: [(Number, [Says; 6]); 10] = [
    (
        Number::Newest,
        [
            (Update, "5.3.0", Title, Record),
            (Installed, "5.3.0", Title, Title),
            (Installed, "5.3.0", Title, Title),
            (Installed, "5.3.0", Title, Title),
            (Installed, "5.3.0", Title, Title),
            (Installed, "5.3.0", Title, Title),
        ],
    ),
    (
        Number::Older,
        [
            (Update, "5.2.0", Title, Title),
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
            (Update, "v5.2.0", Record, Record),
            (Installed, "", Title, Title),
            (Installed, "v5.3.0", Record, Title),
            (Installed, "v5.3.0", Record, Title),
            (Ahead, "v5.4.0", Record, Title),
            (Ahead, "v5.4.0", Record, Title),
        ],
    ),
    (Number::Below, RECORDED),
    (Number::Above, RECORDED),
    (Number::BelowOne, RECORDED),
    (Number::AboveOne, RECORDED),
    (
        Number::Noted,
        [
            (Update, "5.2.0", Title, Title),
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
const RECORDED: [Says; 6] = [
    (Update, "v5.2.0", Record, Record),
    (Update, "v5.2.0", Record, Record),
    (Installed, "v5.3.0", Record, Record),
    (Installed, "v5.3.0", Record, Record),
    (Ahead, "v5.4.0", Record, Record),
    (Ahead, "v5.4.0", Record, Record),
];

/// A title that is not the run's, alone, by `Noted`.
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

/// The same beside an older listed title, a newer one.
const TITLE_BESIDE: [(Number, [[Says; 2]; 3]); 7] = [
    (Number::Newest, [[OLDER_TITLE, NEWER_TITLE]; 3]),
    (Number::Below, [[(Update, "1.0.0", Title, Title); 2]; 3]),
    (Number::Above, [[OLDER_TITLE, (Installed, "6.0.0", Title, Title)]; 3]),
    (Number::BelowOne, [[(Update, "1.0.0", Title, Title); 2]; 3]),
    (Number::AboveOne, [[OLDER_TITLE, (Installed, "6.0.0", Title, Title)]; 3]),
    (Number::Noted, [[OLDER_TITLE; 2], [OLDER_TITLE, NEWER_TITLE], [OLDER_TITLE, (Ahead, "5.4.0", Title, Title)]]),
    (Number::Nothing, [[OLDER_TITLE, NEWER_TITLE]; 3]),
];

const OLDER_TITLE: Says = (Update, "5.2.0", Title, Title);
const NEWER_TITLE: Says = (Installed, "5.3.0", Title, Title);

/// File changed, then gone: signed list first, then added store.
const EVERY: [(Second, [Option<Says>; 4]); 5] = [
    (Second::None, [NEWER_FILE, None, NEWER_FILE, None]),
    // An added store's app needs a script that places it.
    (Second::OlderFile, [OLDER_FILE, OLDER_FILE, NEWER_FILE, None]),
    (Second::NewerFile, [NEWER_FILE, NEWER_FILE, NEWER_FILE, None]),
    (Second::OlderTitle, [Some(OLDER_TITLE); 4]),
    (Second::NewerTitle, [Some(NEWER_TITLE); 4]),
];

/// The same where that title is another app's now.
const EVERY_BESIDE_ANOTHERS: [(Second, [Option<Says>; 4]); 5] = [
    (Second::None, [NEWER_FILE, None, NEWER_FILE, None]),
    (Second::OlderFile, [OLDER_FILE, OLDER_FILE, NEWER_FILE, None]),
    (Second::NewerFile, [NEWER_FILE, NEWER_FILE, NEWER_FILE, None]),
    // There two apps of one store name both titles.
    (Second::OlderTitle, [Some(OLDER_TITLE), Some(OLDER_TITLE), NEWER_FILE, None]),
    (Second::NewerTitle, [Some(NEWER_TITLE), Some(NEWER_TITLE), NEWER_FILE, None]),
];

const OLDER_FILE: Option<Says> = Some((Update, "", File, File));
const NEWER_FILE: Option<Says> = Some((Installed, "", File, File));

/// A payload that changed since tells its version.
const PAYLOAD: [(Program, Says); 2] = [
    (Program::NewestPayload, (Installed, "5.3.0", File, File)),
    (Program::OlderPayload, (Update, "5.2.0", File, File)),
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

impl Second {
    const ALL: [Second; 5] =
        [Second::None, Second::OlderFile, Second::NewerFile, Second::OlderTitle, Second::NewerTitle];

    fn is_title(self) -> bool {
        matches!(self, Second::OlderTitle | Second::NewerTitle)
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
            Number::BelowOne => (number(1, 0), Some(number(5, 3))),
            Number::AboveOne => (number(6, 0), Some(number(5, 3))),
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
