//! What changed between two tables, and the marks it leaves.

use std::collections::BTreeMap;

use super::Release;
use crate::card::read_capped;
use crate::period::NEWS_KEPT;
use crate::platform::Fs;
use crate::storage::NEWS_FILE;

const HEADER: &str = "name\tseen\tmark";
/// Most bytes of the marks, with room to spare.
const MAX_NEWS_BYTES: u64 = 1 << 16;
const NEW: &str = "new";
const UPDATED: &str = "updated";

/// How a new table differs from the kept one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delta {
    pub added: Vec<String>,
    /// Listed in both, with another version or day.
    pub changed: Vec<String>,
    pub gone: Vec<String>,
}

impl Delta {
    /// By name; a name's first row counts.
    pub fn between(kept: &[Release], new: &[Release]) -> Delta {
        let (before, after) = (by_name(kept), by_name(new));
        let mut delta = Delta::default();
        for (name, release) in &after {
            match before.get(name) {
                None => delta.added.push((*name).to_string()),
                Some(old) if old.version != release.version || old.released != release.released => {
                    delta.changed.push((*name).to_string());
                }
                Some(_) => {}
            }
        }
        delta.gone = before.keys().filter(|name| !after.contains_key(*name)).map(|name| (*name).to_string()).collect();
        delta
    }
}

/// Each name's first release.
fn by_name(releases: &[Release]) -> BTreeMap<&str, &Release> {
    let mut found = BTreeMap::new();
    for release in releases {
        found.entry(release.name.as_str()).or_insert(release);
    }
    found
}

/// How the list marks an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    New,
    Updated,
}

impl Mark {
    fn parse(text: &str) -> Option<Mark> {
        match text {
            NEW => Some(Mark::New),
            UPDATED => Some(Mark::Updated),
            _ => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Mark::New => NEW,
            Mark::Updated => UPDATED,
        }
    }
}

/// An app's mark and when a check first saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Seconds since 1970.
    pub seen: u64,
    pub mark: Mark,
}

/// The marks kept on the card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News(pub Vec<Entry>);

impl News {
    pub fn parse(text: &str) -> News {
        let mut lines = text.lines();
        if lines.next() != Some(HEADER) {
            return News::default();
        }
        let entry = |line: &str| {
            let mut cells = line.split('\t');
            let (name, seen, mark) = (cells.next()?, cells.next()?, cells.next()?);
            let entry = Entry { name: name.into(), seen: seen.parse().ok()?, mark: Mark::parse(mark)? };
            (!name.is_empty()).then_some(entry)
        };
        News(lines.filter_map(entry).collect())
    }

    /// The kept marks still shown at `now`.
    pub fn read(fs: &dyn Fs, now: u64) -> News {
        let bytes = read_capped(fs, NEWS_FILE, MAX_NEWS_BYTES).unwrap_or_default();
        News::parse(&String::from_utf8_lossy(&bytes)).fresh(now)
    }

    /// The mark of the app `name`, if any.
    pub fn mark(&self, name: &str) -> Option<Mark> {
        self.0.iter().find(|entry| entry.name == name).map(|entry| entry.mark)
    }

    fn fresh(self, now: u64) -> News {
        let is_fresh = |entry: &Entry| now.saturating_sub(entry.seen) < NEWS_KEPT.as_secs();
        News(self.0.into_iter().filter(is_fresh).collect())
    }

    /// Marks after `delta` at `now`; none for a first table.
    pub fn after(self, delta: &Delta, now: u64, is_first: bool) -> News {
        if is_first {
            return News::default();
        }
        let mut entries: Vec<Entry> = self.fresh(now).0;
        entries.retain(|entry| !delta.gone.contains(&entry.name));
        let mut put = |name: &String, mark: Mark| match entries.iter_mut().find(|entry| entry.name == *name) {
            // A new app stays new through its updates.
            Some(entry) if entry.mark == Mark::New && mark == Mark::Updated => {}
            Some(entry) => *entry = Entry { name: name.clone(), seen: now, mark },
            None => entries.push(Entry { name: name.clone(), seen: now, mark }),
        };
        delta.added.iter().for_each(|name| put(name, Mark::New));
        delta.changed.iter().for_each(|name| put(name, Mark::Updated));
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        News(entries)
    }

    pub fn text(&self) -> String {
        let lines = self.0.iter().map(|entry| format!("{}\t{}\t{}\n", entry.name, entry.seen, entry.mark.text()));
        format!("{HEADER}\n{}", lines.collect::<String>())
    }
}

#[cfg(test)]
mod tests;
