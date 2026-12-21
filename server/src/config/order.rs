//! A list ordered by name, size or date, either way.

use std::cmp::Ordering;

use crate::paths::compare_names;
use crate::platform::Entry;

/// What entries are compared by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Date,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub key: SortKey,
    /// Z to A, largest first or newest first.
    pub is_descending: bool,
}

/// What an order compares items by.
pub trait Sorted {
    fn name(&self) -> &str;
    fn size(&self) -> u64;
    /// Seconds since 1970, when known.
    fn time(&self) -> Option<u64>;
}

impl Sorted for Entry {
    fn name(&self) -> &str {
        &self.name
    }

    fn size(&self) -> u64 {
        self.size
    }

    fn time(&self) -> Option<u64> {
        self.mtime
    }
}

impl Order {
    /// Names A to Z; sizes largest first; dates newest first.
    pub fn by(key: SortKey) -> Order {
        Order { key, is_descending: key != SortKey::Name }
    }

    pub fn reversed(self) -> Order {
        Order { is_descending: !self.is_descending, ..self }
    }

    /// Folders first, then in this order.
    pub fn apply(self, entries: &mut [Entry]) {
        entries.sort_unstable_by(|left, right| {
            (!left.is_folder).cmp(&!right.is_folder).then_with(|| self.compare(left, right))
        });
    }

    /// Ties go by name; unknown times go last.
    pub fn compare<T: Sorted>(self, left: &T, right: &T) -> Ordering {
        let (first, second) = if self.is_descending { (right, left) } else { (left, right) };
        match self.key {
            SortKey::Name => compare_names(first.name(), second.name()),
            SortKey::Size => first.size().cmp(&second.size()).then_with(|| compare_names(left.name(), right.name())),
            SortKey::Date => {
                let unknown = left.time().is_none().cmp(&right.time().is_none());
                unknown.then(first.time().cmp(&second.time())).then_with(|| compare_names(left.name(), right.name()))
            }
        }
    }
}

/// How a folder's list is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub order: Order,
    pub has_sizes: bool,
    pub has_dates: bool,
    pub has_hidden: bool,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout { order: Order::default(), has_sizes: true, has_dates: false, has_hidden: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool, size: u64, mtime: Option<u64>) -> Entry {
        Entry { name: name.into(), is_folder: dir, size, mtime, is_hidden: false }
    }

    fn names(order: Order) -> Vec<String> {
        let mut entries = vec![
            entry("b.cia", false, 30, Some(200)),
            entry("Zeta", true, 0, Some(50)),
            entry("a.txt", false, 30, None),
            entry("C.zip", false, 10, Some(300)),
            entry("alpha", true, 0, None),
        ];
        order.apply(&mut entries);
        entries.into_iter().map(|entry| entry.name).collect()
    }

    #[test]
    fn folders_lead_every_order_and_ties_go_by_name() {
        assert_eq!(names(Order::default()), ["alpha", "Zeta", "a.txt", "b.cia", "C.zip"]);
        assert_eq!(names(Order::by(SortKey::Name).reversed()), ["Zeta", "alpha", "C.zip", "b.cia", "a.txt"]);
        assert_eq!(names(Order::by(SortKey::Size)), ["alpha", "Zeta", "a.txt", "b.cia", "C.zip"]);
        assert_eq!(names(Order::by(SortKey::Size).reversed()), ["alpha", "Zeta", "C.zip", "a.txt", "b.cia"]);
    }

    #[test]
    fn dates_put_unknown_times_last_either_way() {
        assert!(Order::by(SortKey::Date).is_descending && !Order::by(SortKey::Name).is_descending);
        assert_eq!(names(Order::by(SortKey::Date)), ["Zeta", "alpha", "C.zip", "b.cia", "a.txt"]);
        assert_eq!(names(Order::by(SortKey::Date).reversed()), ["Zeta", "alpha", "b.cia", "C.zip", "a.txt"]);
    }
}
