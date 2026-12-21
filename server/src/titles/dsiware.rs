//! DSiWare titles against the HOME Menu's limit.

use std::collections::HashSet;

use lang::{Label, Locale};

use crate::json::Object;
use crate::platform::{Media, Title};
use crate::title_id::Kind;

pub const HOME_MENU_LIMIT: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    pub now: usize,
    pub after: usize,
}

impl Count {
    pub fn needs_warning(self) -> bool {
        self.after > HOME_MENU_LIMIT
    }
}

/// Counts now and after the distinct titles in `installing`.
pub fn count(titles: &[Title], installing: &[u64]) -> Option<Count> {
    let is_dsiware = |id: &u64| Kind::of(*id) == Kind::DsiWare;
    if !installing.is_empty() && !installing.iter().any(is_dsiware) {
        return None;
    }
    let installed: HashSet<u64> = titles
        .iter()
        .filter(|title| title.media == Some(Media::Nand) && is_dsiware(&title.id))
        .map(|title| title.id)
        .collect();
    let now = installed.len();
    let after = installing
        .iter()
        .copied()
        .filter(is_dsiware)
        .fold(installed, |mut all, id| {
            all.insert(id);
            all
        })
        .len();
    Some(Count { now, after })
}

/// The count over packages read; a part reading only warns.
pub fn settled(titles: &[Title], read: &[u64], is_whole: bool) -> Option<Count> {
    count(titles, read).filter(|count| !read.is_empty() && (is_whole || count.needs_warning()))
}

/// Titles held once `title` is in, if past the limit.
pub fn passed(titles: &[Title], title: u64) -> Option<usize> {
    count(titles, &[title]).filter(|count| count.needs_warning()).map(|count| count.after)
}

/// The titles held and the limit, for the API.
pub fn json(installed: usize) -> Object {
    Object::new().number("installed", installed as u64).number("limit", HOME_MENU_LIMIT as u64)
}

/// What the HOME Menu shows of `held` titles, in words.
pub fn words(held: usize, locale: Locale) -> String {
    let (held, limit) = (locale.marks.count(held as u64), locale.marks.count(HOME_MENU_LIMIT as u64));
    locale.language.fill(Label::JobDsiware, &[&held, &limit])
}

#[cfg(test)]
mod tests {
    use super::*;

    const DSIWARE: u64 = 0x0004_8004_0000_1000;
    const GAME: u64 = 0x0004_0000_0000_2000;

    fn title(id: u64, media: Media) -> Title {
        Title { id, media: Some(media), ..Title::default() }
    }

    fn installed(count: usize) -> Vec<Title> {
        (0..count).map(|n| title(DSIWARE + n as u64, Media::Nand)).collect()
    }

    #[test]
    fn no_dsiware_installed_counts_zero_then_one() {
        assert_eq!(count(&[], &[]), Some(Count { now: 0, after: 0 }));
        assert_eq!(count(&[], &[DSIWARE]), Some(Count { now: 0, after: 1 }));
    }

    #[test]
    fn three_installed_count_three_and_a_new_title_counts_once() {
        let titles = installed(3);
        let adding = DSIWARE + 3;
        assert_eq!(count(&titles, &[adding, adding]), Some(Count { now: 3, after: 4 }));
    }

    #[test]
    fn thirty_nine_installed_and_one_more_does_not_warn() {
        let count = count(&installed(39), &[DSIWARE + 39]).unwrap();
        assert_eq!(count, Count { now: 39, after: 40 });
        assert!(!count.needs_warning());
    }

    #[test]
    fn forty_installed_and_one_more_warns() {
        let count = count(&installed(40), &[DSIWARE + 40]).unwrap();
        assert_eq!(count, Count { now: 40, after: 41 });
        assert!(count.needs_warning());
    }

    #[test]
    fn forty_installed_and_a_newer_version_keeps_forty_without_warning() {
        let count = count(&installed(40), &[DSIWARE]).unwrap();
        assert_eq!(count, Count { now: 40, after: 40 });
        assert!(!count.needs_warning());
    }

    #[test]
    fn ds_system_titles_and_titles_on_the_card_are_not_counted() {
        let titles = [
            title(DSIWARE, Media::Sd),
            title(0x0004_8005_0000_3000, Media::Nand),
            title(0x0004_800F_0000_3000, Media::Nand),
            title(GAME, Media::Nand),
        ];
        assert_eq!(count(&titles, &[DSIWARE + 1]), Some(Count { now: 0, after: 1 }));
    }

    #[test]
    fn another_kind_of_title_has_no_count() {
        assert_eq!(count(&installed(3), &[GAME]), None);
    }

    #[test]
    fn the_same_title_twice_takes_one_place() {
        let count = settled(&installed(39), &[DSIWARE + 39, DSIWARE + 39], true).unwrap();
        assert_eq!(count, Count { now: 39, after: 40 });
        assert!(!count.needs_warning());
    }

    #[test]
    fn an_update_of_an_installed_title_takes_no_place() {
        let count = settled(&installed(40), &[DSIWARE + 7, DSIWARE + 8], true).unwrap();
        assert_eq!(count, Count { now: 40, after: 40 });
    }

    #[test]
    fn packages_that_were_not_read_leave_no_count() {
        assert_eq!(settled(&installed(3), &[], true), None);
        assert_eq!(settled(&installed(3), &[GAME], true), None);
    }

    #[test]
    fn a_part_of_the_packages_counts_only_when_it_already_passes() {
        assert_eq!(settled(&installed(3), &[DSIWARE + 3], false), None);
        let over = settled(&installed(40), &[DSIWARE + 40], false).unwrap();
        assert_eq!(over, Count { now: 40, after: 41 });
    }

    #[test]
    fn a_new_title_passes_when_it_makes_forty_one() {
        assert_eq!(passed(&installed(40), DSIWARE + 40), Some(41));
        assert_eq!(passed(&installed(39), DSIWARE + 39), None);
        assert_eq!(passed(&installed(40), GAME), None);
    }
}
