//! The cache of what each game's newest version says.

use std::io;

use super::hash::Hash;
use super::info::Info;
use super::layout::{GAMES_FOLDER, games_root, id_of};
use super::versions::found_in;
use crate::card::{self, dirs};
use crate::paths;
use crate::platform::Fs;
use crate::storage::saves::Game;
use crate::title_id;

/// The index's file, beside the folders it describes.
const INDEX_FILE: &str = "index.tsv";
/// More than any index holds.
const INDEX_BYTES_MAX: u64 = 1 << 20;
const HEADER: &str = "key\tchosen\tfingerprint\tcontent\tseq";

/// One game's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `3ds/` and the game's ID.
    pub key: String,
    /// Whether the game is backed up at start.
    pub is_chosen: bool,
    pub fingerprint: Option<Hash>,
    /// The content hash of the newest version.
    pub content: Option<Hash>,
    /// The sequence of the newest version; 0 when none.
    pub seq: u64,
}

impl Row {
    fn new(key: String) -> Row {
        Row { key, is_chosen: false, fingerprint: None, content: None, seq: 0 }
    }

    fn note(&mut self, info: &Info) {
        self.fingerprint.clone_from(&info.fingerprint);
        self.content = Some(info.content.clone());
        self.seq = info.seq;
    }

    fn text(&self) -> String {
        let hash = |hash: &Option<Hash>| hash.as_ref().map_or_default(Hash::to_string);
        let chosen = if self.is_chosen { "1" } else { "0" };
        format!("{}\t{chosen}\t{}\t{}\t{}\n", self.key, hash(&self.fingerprint), hash(&self.content), self.seq)
    }

    fn parse(line: &str) -> Option<Row> {
        let fields: Vec<&str> = line.split('\t').collect();
        let [key, chosen, fingerprint, content, seq] = fields.try_into().ok()?;
        let hash = |word: &str| if word.is_empty() { Some(None) } else { Hash::parse(word).map(Some) };
        Some(Row {
            key: valid_key(key)?.to_string(),
            is_chosen: flag(chosen)?,
            fingerprint: hash(fingerprint)?,
            content: hash(content)?,
            seq: seq.parse().ok()?,
        })
    }
}

fn flag(word: &str) -> Option<bool> {
    match word {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn key_of_id(id: u64) -> String {
    format!("{GAMES_FOLDER}/{}", title_id::hex(id))
}

/// `key` when it names a 3DS game by its ID.
fn valid_key(key: &str) -> Option<&str> {
    let id = key.strip_prefix(GAMES_FOLDER)?.strip_prefix('/')?;
    (id == title_id::hex(title_id::parse(id)?).to_string()).then_some(key)
}

/// Rows by game key, sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    rows: Vec<Row>,
}

impl Index {
    pub fn key_of(game: &Game) -> String {
        key_of_id(game.id)
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn row(&self, game: &Game) -> Option<&Row> {
        let key = Index::key_of(game);
        self.rows.iter().find(|row| row.key == key)
    }

    pub fn is_chosen(&self, game: &Game) -> bool {
        self.row(game).is_some_and(|row| row.is_chosen)
    }

    pub fn set_chosen(&mut self, game: &Game, is_chosen: bool) {
        self.row_for(Index::key_of(game)).is_chosen = is_chosen;
    }

    /// Notes what `info`, the newest version of `game`, says.
    pub fn record(&mut self, game: &Game, info: &Info) {
        self.row_for(Index::key_of(game)).note(info);
    }

    /// Notes the marker the newest version now stands for.
    pub fn record_fingerprint(&mut self, game: &Game, fingerprint: Hash) {
        self.row_for(Index::key_of(game)).fingerprint = Some(fingerprint);
    }

    /// The row under `key`, made when missing.
    fn row_for(&mut self, key: String) -> &mut Row {
        let at = match self.rows.binary_search_by(|row| row.key.cmp(&key)) {
            Ok(at) => at,
            Err(at) => {
                self.rows.insert(at, Row::new(key));
                at
            }
        };
        &mut self.rows[at]
    }

    fn text(&self) -> String {
        let rows: String = self.rows.iter().map(Row::text).collect();
        format!("{HEADER}\n{rows}")
    }

    /// None unless every line is whole and no key repeats.
    fn parse(text: &str) -> Option<Index> {
        let mut lines = text.lines();
        (lines.next()? == HEADER).then_some(())?;
        let mut rows = Vec::new();
        for line in lines {
            rows.push(Row::parse(line)?);
        }
        for i in 1..rows.len() {
            let mut at = i;
            while at > 0 && rows[at - 1].key > rows[at].key {
                rows.swap(at - 1, at);
                at -= 1;
            }
        }
        rows.windows(2).all(|pair| pair[0].key != pair[1].key).then_some(Index { rows })
    }

    fn read_text(fs: &dyn Fs) -> Option<String> {
        let path = paths::join(dirs::SAVES, INDEX_FILE);
        let bytes = card::read_kept(fs, &path, INDEX_BYTES_MAX).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The index file, when it is whole.
    pub fn stored(fs: &dyn Fs) -> Option<Index> {
        Index::parse(&Index::read_text(fs)?)
    }

    /// The stored index, else one rebuilt from the folders.
    pub fn load(fs: &dyn Fs) -> Index {
        match Index::read_text(fs) {
            None => Index::rebuilt(fs, &[]),
            Some(text) => Index::parse(&text).unwrap_or_else(|| Index::rebuilt(fs, &chosen_in(&text))),
        }
    }

    /// The index the folders hold; `chosen` keys stay chosen.
    pub fn rebuilt(fs: &dyn Fs, chosen: &[String]) -> Index {
        let mut index = Index::default();
        for entry in card::listed(fs, &games_root()).into_iter().filter(|entry| entry.is_folder) {
            let Some(id) = id_of(&entry.name) else { continue };
            let versions = found_in(fs, &paths::join(&games_root(), &entry.name));
            let Some(info) = versions.into_iter().find_map(|found| found.info) else { continue };
            let row = index.row_for(key_of_id(id));
            if row.content.is_none() || info.seq > row.seq {
                row.note(&info);
            }
        }
        for key in chosen {
            index.row_for(key.clone()).is_chosen = true;
        }
        index
    }

    /// Writes the index whole beside the folders.
    pub fn store(&self, fs: &dyn Fs) -> io::Result<()> {
        card::ensure_dirs(fs, dirs::SAVES)?;
        card::write_whole(fs, &paths::join(dirs::SAVES, INDEX_FILE), self.text().as_bytes())
    }
}

/// The keys a damaged file still marks as chosen.
fn chosen_in(text: &str) -> Vec<String> {
    let marked = |line: &str| {
        let mut fields = line.split('\t');
        let (key, chosen) = (valid_key(fields.next()?)?, fields.next()?);
        flag(chosen)?.then(|| key.to_string())
    };
    text.lines().filter_map(marked).collect()
}
