//! An app's details file, as the homebrew table publishes it.

use sha2::{Digest, Sha256};

use super::place;
use super::script::{MOST_STEPS, Plan, Step, field, link};
use super::words::{MOST_NAME_BYTES, Shape};
use crate::bytes::hex;
use crate::failure::{Failure, Fault};

/// The largest details file read, in bytes.
pub const MOST_FILE_BYTES: usize = 96 * 1024;
/// Hex digits of its SHA-256 that name it.
pub const NAME_DIGITS: usize = 32;
/// The most scripts one app offers.
pub const MOST_SCRIPTS: usize = 32;
/// The line kinds read, by their first cell.
const KINDS: [&str; 7] = ["wiki", "before", "notes", "shot", "save", "script", "step"];
pub(super) const MOST_SHOTS: usize = 64;
const MOST_SAVES: usize = 32;
/// The longest notice shown before an install, in bytes.
pub(super) const MOST_BEFORE_BYTES: usize = 1024;
/// The longest release notes kept, in bytes.
pub(super) const MOST_NOTES_BYTES: usize = 64 * 1024;

/// How a screenshot splits across both screens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShotLayout {
    /// Detect bars when the source is unknown.
    #[default]
    Auto,
    /// Combined 3DS screens, full-size or five-times shrunk.
    Ctr,
    /// Stacked DS screens.
    Ds,
}

/// A picture of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    pub link: String,
    pub caption: String,
    pub layout: ShotLayout,
}

/// Where an app keeps its saves, says its table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    /// `cia`, `3dsx` or `any`.
    pub form: String,
    /// A card folder; `./` starts one beside the app.
    pub path: String,
    /// Name patterns joined by `|`.
    pub files: String,
    /// Patterns of files beside them that are no saves.
    pub not_save: String,
    pub holds: String,
    pub makes_folder: String,
    pub trust: String,
}

/// One download that an app offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub name: String,
    /// As the store words it, such as `3 MiB`.
    pub size: Option<String>,
    /// `git`, `nightly` or `prerelease`, for builds that may break.
    pub build: Option<String>,
    /// Its steps, or why this console does not run them.
    pub plan: Result<Plan, Fault>,
}

/// What the Store knows about one app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub wiki: Option<String>,
    /// What to read before an install.
    pub before: Option<String>,
    pub notes: String,
    pub shots: Vec<Shot>,
    pub saves: Vec<Save>,
    pub scripts: Vec<Script>,
}

/// The table's name for a details file of `bytes`.
fn name_of(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)[..NAME_DIGITS / 2]).to_ascii_lowercase()
}

/// `raw` with its escapes read; none for a wrong one.
pub(super) fn unescape(raw: &str) -> Option<String> {
    let mut text = String::with_capacity(raw.len());
    let mut letters = raw.chars();
    while let Some(letter) = letters.next() {
        text.push(match letter {
            '\\' => match letters.next()? {
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                '\\' => '\\',
                _ => return None,
            },
            letter => letter,
        });
    }
    Some(text)
}

/// `text` as a name, a caption or a save field.
fn name(text: &str) -> Option<String> {
    Shape::Line.read(text, MOST_NAME_BYTES)
}

impl Script {
    /// A script line's name, and its fields by name.
    #[optimize(size)]
    fn parse(cells: &[String]) -> Option<Script> {
        let (title, fields) = cells.split_first()?;
        // None for a value too long.
        let text = |wanted: &str| match field(fields, wanted) {
            Some(value) => name(value).map(Some),
            None => Some(None),
        };
        let (size, build) = (text("size")?, text("type")?);
        Some(Script { name: name(title)?, size, build, plan: Ok(Plan::default()) })
    }

    /// Adds a step; the first one refused decides.
    #[optimize(size)]
    pub(super) fn add(&mut self, cells: &[String]) {
        let Ok(plan) = &mut self.plan else { return };
        let step = match cells.split_first() {
            Some((kind, fields)) if plan.steps.len() < MOST_STEPS => Step::parse(kind, fields),
            _ => Err(Failure::ScriptStep.into()),
        };
        match step {
            Ok(step) => plan.steps.push(step),
            Err(fault) => self.plan = Err(fault),
        }
    }

    /// Refuses a script of no steps: it places nothing.
    pub(super) fn finish(&mut self) {
        if self.plan.as_ref().is_ok_and(|plan| plan.steps.is_empty()) {
            self.plan = Err(Failure::ScriptStep.into());
        }
    }
}

impl Details {
    /// Reads `bytes`, if the signed table calls them `name`.
    #[optimize(size)]
    pub fn read(bytes: &[u8], name: &str) -> Result<Details, Fault> {
        if bytes.len() > MOST_FILE_BYTES {
            return Err(Failure::ReplyTooLarge.into());
        }
        if !name_of(bytes).eq_ignore_ascii_case(name) {
            return Err(Failure::DetailsMismatch.into());
        }
        let text = std::str::from_utf8(bytes).ok();
        text.and_then(Details::parse).ok_or_else(|| Failure::InvalidReply.into())
    }

    /// None when a known line is damaged or too long.
    #[optimize(size)]
    fn parse(text: &str) -> Option<Details> {
        let mut details = Details::default();
        for line in text.lines() {
            let mut cells = line.split('\t');
            // Later tables may say more.
            let Some(kind) = cells.next().filter(|kind| KINDS.contains(kind)) else { continue };
            let mut decoded = Vec::new();
            for cell in cells {
                decoded.push(unescape(cell)?);
            }
            details.add(kind, &decoded)?;
        }
        details.scripts.iter_mut().for_each(Script::finish);
        Some(details)
    }

    #[optimize(size)]
    fn add(&mut self, kind: &str, cells: &[String]) -> Option<()> {
        match kind {
            // A link no script may follow is not shown.
            "wiki" => self.wiki = link(cells.first()?).ok(),
            "before" => self.before = Some(Shape::Lines.read(cells.first()?, MOST_BEFORE_BYTES)?),
            "notes" => self.notes = Shape::Lines.cut(cells.first()?, MOST_NOTES_BYTES),
            "shot" if self.shots.len() < MOST_SHOTS => {
                let (link, caption) = (link(cells.first()?), name(cells.get(1).map_or("", String::as_str))?);
                self.shots.extend(link.ok().map(|link| Shot { link, caption, layout: ShotLayout::Auto }));
            }
            "save" if self.saves.len() < MOST_SAVES => {
                let field = |at: usize| name(cells.get(at)?);
                let save = Save {
                    form: field(0)?,
                    path: String::new(),
                    files: field(2)?,
                    not_save: field(3)?,
                    holds: field(4)?,
                    makes_folder: field(5)?,
                    trust: field(6)?,
                };
                // A folder no script may reach holds no saves.
                self.saves.extend(place::saves(cells.get(1)?).ok().map(|path| Save { path, ..save }));
            }
            "script" if self.scripts.len() < MOST_SCRIPTS => self.scripts.push(Script::parse(cells)?),
            "step" => self.scripts.last_mut()?.add(cells),
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests;
