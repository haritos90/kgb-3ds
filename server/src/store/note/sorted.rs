//! Sorted string-keyed map backed by a flat vector.

use std::cmp::Ordering;

/// Entries kept sorted by unique key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PathMap<V>(Vec<(String, V)>);

impl<V> Default for PathMap<V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<V> PathMap<V> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    fn index(&self, key: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(kept, _)| kept.as_str().cmp(key))
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        self.index(key).ok().map(|at| &self.0[at].1)
    }

    pub fn find_mut(&mut self, key: &str) -> Option<&mut V> {
        self.index(key).ok().map(|at| &mut self.0[at].1)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.index(key).is_ok()
    }

    /// Inserts `value` at `key`, replacing any existing entry.
    pub fn insert(&mut self, key: String, value: V) {
        if self.0.last().is_none_or(|(last, _)| last.as_str() < key.as_str()) {
            self.0.push((key, value));
            return;
        }
        match self.index(&key) {
            Ok(at) => self.0[at].1 = value,
            Err(at) => self.0.insert(at, (key, value)),
        }
    }

    /// Inserts `make()` at `key` if absent.
    pub fn insert_if_missing(&mut self, key: String, make: impl FnOnce() -> V) {
        if self.0.last().is_none_or(|(last, _)| last.as_str() < key.as_str()) {
            self.0.push((key, make()));
            return;
        }
        if let Err(at) = self.index(&key) {
            self.0.insert(at, (key, make()));
        }
    }

    /// Updates an existing entry or inserts `make()`.
    pub fn upsert(&mut self, key: String, modify: impl FnOnce(&mut V), make: impl FnOnce() -> V) {
        if self.0.last().is_none_or(|(last, _)| last.as_str() < key.as_str()) {
            self.0.push((key, make()));
            return;
        }
        match self.index(&key) {
            Ok(at) => modify(&mut self.0[at].1),
            Err(at) => self.0.insert(at, (key, make())),
        }
    }

    pub fn pop_last(&mut self) -> Option<(String, V)> {
        self.0.pop()
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&String, &mut V) -> bool) {
        let mut write = 0;
        for read in 0..self.0.len() {
            let kept = {
                let (key, value) = &mut self.0[read];
                keep(key, value)
            };
            if kept {
                if write != read {
                    self.0.swap(write, read);
                }
                write += 1;
            }
        }
        self.0.truncate(write);
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&String, &V)> {
        self.0.iter().map(|(key, value)| (key, value))
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &String> {
        self.0.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> {
        self.0.iter().map(|(_, value)| value)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> {
        self.0.iter_mut().map(|(_, value)| value)
    }

    /// Re-keys entries whose value changes, keeping sorted order.
    pub fn rekey(&mut self, mut next_key: impl FnMut(&mut V) -> Option<String>) {
        let mut changed = false;
        for (key, value) in &mut self.0 {
            if let Some(next) = next_key(value) {
                *key = next;
                changed = true;
            }
        }
        if changed {
            *self = Self::from_entries(std::mem::take(&mut self.0), true);
        }
    }

    /// Sorts and deduplicates `entries`; `keep_last` picks duplicates.
    #[inline(never)]
    pub fn from_entries(mut entries: Vec<(String, V)>, keep_last: bool) -> Self {
        if entries.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return Self(entries);
        }
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        let mut write = 0;
        for read in 0..entries.len() {
            if write > 0 && entries[write - 1].0 == entries[read].0 {
                if keep_last {
                    entries.swap(write - 1, read);
                }
            } else {
                if write != read {
                    entries.swap(write, read);
                }
                write += 1;
            }
        }
        entries.truncate(write);
        Self(entries)
    }

    /// Merges sorted `other` in linear time; `overwrite` picks `other`.
    #[inline(never)]
    pub fn merge(&mut self, other: Self, overwrite: bool) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        if self.0.last().is_some_and(|(last, _)| last < &other.0[0].0) {
            self.0.extend(other.0);
            return;
        }
        let mut left = std::mem::take(&mut self.0).into_iter();
        let mut right = other.0.into_iter();
        let mut merged = Vec::with_capacity(left.len() + right.len());
        while let (Some((left_key, _)), Some((right_key, _))) = (left.as_slice().first(), right.as_slice().first()) {
            let picked = match left_key.cmp(right_key) {
                Ordering::Less => left.next(),
                Ordering::Greater => right.next(),
                Ordering::Equal => {
                    let (old, new) = (left.next(), right.next());
                    if overwrite { new } else { old }
                }
            };
            if let Some(entry) = picked {
                merged.push(entry);
            }
        }
        merged.extend(left);
        merged.extend(right);
        self.0 = merged;
    }

    #[inline(never)]
    fn extend_from(&mut self, mut added: Vec<(String, V)>) {
        if added.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = Self::from_entries(added, true);
            return;
        }
        let is_ordered = self.0.last().is_some_and(|(last, _)| last < &added[0].0)
            && added.windows(2).all(|pair| pair[0].0 < pair[1].0);
        if is_ordered {
            self.0.append(&mut added);
            return;
        }
        let other = Self::from_entries(added, true);
        self.merge(other, true);
    }
}

impl<V> IntoIterator for PathMap<V> {
    type Item = (String, V);
    type IntoIter = std::vec::IntoIter<(String, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<V> Extend<(String, V)> for PathMap<V> {
    fn extend<I: IntoIterator<Item = (String, V)>>(&mut self, iter: I) {
        self.extend_from(iter.into_iter().collect());
    }
}

impl<V> FromIterator<(String, V)> for PathMap<V> {
    fn from_iter<I: IntoIterator<Item = (String, V)>>(iter: I) -> Self {
        Self::from_entries(iter.into_iter().collect(), true)
    }
}

impl<V, const N: usize> From<[(String, V); N]> for PathMap<V> {
    fn from(entries: [(String, V); N]) -> Self {
        entries.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::PathMap;

    #[test]
    fn keeps_sorted_unique_order_and_last_wins_on_extend() {
        let mut map = PathMap::from([("/c".into(), 1), ("/a".into(), 2), ("/b".into(), 3)]);
        assert_eq!(map.keys().map(String::as_str).collect::<Vec<_>>(), ["/a", "/b", "/c"]);
        map.insert_if_missing("/b".into(), || 99);
        assert_eq!(map.get("/b"), Some(&3));
        map.upsert("/b".into(), |value| *value = 30, || 0);
        map.upsert("/d".into(), |_| {}, || 4);
        map.extend([("/a".into(), 20), ("/0".into(), 0)]);
        assert_eq!(
            map.iter().map(|(key, val)| (key.as_str(), *val)).collect::<Vec<_>>(),
            [("/0", 0), ("/a", 20), ("/b", 30), ("/c", 1), ("/d", 4),]
        );
        assert_eq!(map.pop_last(), Some(("/d".into(), 4)));
        map.retain(|key, _| key != "/b");
        assert_eq!(map.len(), 3);
        assert!(!map.contains_key("/b"));
    }
}
