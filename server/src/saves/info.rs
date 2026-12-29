//! What a version's `backup.ini` says about it.

use super::hash::Hash;
use crate::config::registry::Line;
use crate::title_id;

/// The file whose presence marks the new layout.
pub(super) const INFO_FILE: &str = "backup.ini";
/// More than any `backup.ini` holds.
pub(super) const INFO_BYTES_MAX: u64 = 4096;
/// The `keep` word of a version kept through every clean-up.
pub(super) const FOREVER: &str = "forever";

/// What the saved data is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveKind {
    Game3ds,
    Gba,
    Ds,
    DsiWare,
}

impl SaveKind {
    pub fn word(self) -> &'static str {
        match self {
            SaveKind::Game3ds => "3ds",
            SaveKind::Gba => "gba",
            SaveKind::Ds => "ds",
            SaveKind::DsiWare => "dsiware",
        }
    }

    fn parse(word: &str) -> Option<SaveKind> {
        [SaveKind::Game3ds, SaveKind::Gba, SaveKind::Ds, SaveKind::DsiWare].into_iter().find(|kind| kind.word() == word)
    }
}

/// Why a version was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Found changed at start.
    Auto,
    Manual,
    BeforeRestore,
    BeforeInstall,
    Cloud,
}

impl Origin {
    pub fn word(self) -> &'static str {
        match self {
            Origin::Auto => "auto",
            Origin::Manual => "manual",
            Origin::BeforeRestore => "before-restore",
            Origin::BeforeInstall => "before-install",
            Origin::Cloud => "cloud",
        }
    }

    fn parse(word: &str) -> Option<Origin> {
        [Origin::Auto, Origin::Manual, Origin::BeforeRestore, Origin::BeforeInstall, Origin::Cloud]
            .into_iter()
            .find(|origin| origin.word() == word)
    }
}

/// One version's `backup.ini`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub id: u64,
    pub name: String,
    pub kind: SaveKind,
    /// The game's own version, such as `1.5.0`.
    pub version: Option<String>,
    /// Orders a game's versions; the clock never does.
    pub seq: u64,
    pub content: Hash,
    /// The change marker the save had when this was taken.
    pub fingerprint: Option<Hash>,
    /// The content hash of the version this one followed.
    pub parent: Option<Hash>,
    pub origin: Origin,
    pub device: Option<String>,
    /// Kept through every automatic clean-up.
    pub is_kept: bool,
}

/// `text` on one line, as `Line::parse` reads it back.
pub(super) fn one_line(text: &str) -> String {
    let spaced: String = text.chars().map(|character| if character.is_control() { ' ' } else { character }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` with `key` set to `word`, or dropped if none.
pub(super) fn with_word(text: &str, key: &str, word: Option<&str>) -> String {
    let is_key = |line: &&str| Line::parse(line).is_some_and(|line| line.key == key);
    let mut lines: Vec<String> = Vec::new();
    let mut is_set = false;
    for line in text.lines() {
        if !is_key(&line) {
            lines.push(line.to_string());
        } else if let (Some(word), false) = (word, is_set) {
            lines.push(format!("{key}={word}"));
            is_set = true;
        }
    }
    if let (Some(word), false) = (word, is_set) {
        lines.push(format!("{key}={word}"));
    }
    lines.iter().flat_map(|line| [line.as_str(), "\n"]).collect()
}

impl Info {
    /// None when a key every version has is missing.
    #[inline(never)]
    #[optimize(size)]
    pub fn parse(text: &str) -> Option<Info> {
        let lines: Vec<Line> = text.lines().filter_map(Line::parse).collect();
        let word = |key: &str| lines.iter().rev().find(|line| line.key == key).map(|line| line.word);
        let optional = |key: &str| word(key).filter(|word| !word.is_empty()).map(str::to_string);
        Some(Info {
            id: title_id::parse(word("id")?)?,
            name: word("name").unwrap_or_default().to_string(),
            kind: SaveKind::parse(word("kind")?)?,
            version: optional("version"),
            seq: word("seq")?.parse().ok()?,
            content: Hash::parse(word("content")?)?,
            fingerprint: word("fingerprint").map_or_default(Hash::parse),
            parent: word("parent").map_or_default(Hash::parse),
            origin: Origin::parse(word("origin")?)?,
            device: optional("device"),
            is_kept: word("keep") == Some(FOREVER),
        })
    }

    /// The file's text, keys in the order readers expect.
    #[inline(never)]
    #[optimize(size)]
    pub fn text(&self) -> String {
        let keep = self.is_kept.then(|| FOREVER.to_string());
        let rows = [
            ("id", Some(title_id::hex(self.id).to_string())),
            ("name", Some(one_line(&self.name))),
            ("kind", Some(self.kind.word().to_string())),
            ("version", self.version.as_deref().map(one_line)),
            ("seq", Some(self.seq.to_string())),
            ("content", Some(self.content.to_string())),
            ("fingerprint", self.fingerprint.as_ref().map(Hash::to_string)),
            ("parent", self.parent.as_ref().map(Hash::to_string)),
            ("origin", Some(self.origin.word().to_string())),
            ("device", self.device.as_deref().map(one_line)),
            ("keep", keep),
        ];
        rows.into_iter().filter_map(|(key, word)| Some(format!("{key}={}\n", word?))).collect()
    }
}
