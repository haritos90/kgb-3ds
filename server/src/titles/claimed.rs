//! Which app a title is when several list its ID.

use crate::homebrew::Release;
use crate::homebrew::standing::{self, lists_title};

/// Shorter names are part of too many others.
const PART_MIN: usize = 4;

/// The letters and digits of `name`, whatever their case.
fn plain(name: &str) -> String {
    name.chars().filter(|letter| letter.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Whether one name holds the other.
fn is_part(one: &str, other: &str) -> bool {
    one.len().min(other.len()) >= PART_MIN && (one.contains(other) || other.contains(one))
}

/// The one of several apps listing `title` that `name` tells.
fn by_name(releases: &[Release], title: u64, name: &str) -> Option<usize> {
    let listing: Vec<usize> = (0..releases.len()).filter(|at| lists_title(&releases[*at], title)).collect();
    if listing.len() < 2 {
        return None;
    }
    let (name, names) = (plain(name), listing.iter().map(|at| plain(&releases[*at].name)).collect::<Vec<_>>());
    let only = |is_it: fn(&str, &str) -> bool| {
        let mut found = listing.iter().zip(&names).filter(|(_, own)| is_it(own, &name)).map(|(at, _)| *at);
        found.next().filter(|_| found.next().is_none())
    };
    only(|own, name| own == name).or_else(|| only(is_part))
}

/// By the title's ID, then its name; else the first.
pub fn release_of(releases: &[Release], title: u64, name: &str) -> Option<usize> {
    by_name(releases, title, name).or_else(|| standing::release_of_app(releases, title))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::homebrew::tests::app;

    const TITLE: u64 = 0x0004_0000_0FA0_0100;

    fn listing(names: &[&str]) -> Vec<Release> {
        names.iter().map(|name| Release { ids: vec![0xF_A001], ..app(name, "v1", "") }).collect()
    }

    #[test]
    fn a_name_tells_apart_the_apps_that_list_one_id() {
        let releases = listing(&["Paddle", "Paddle 2 beta", "Relay-3DS", "Paddle"]);
        let of = |name| by_name(&releases[..3], TITLE, name);
        assert_eq!(of("Paddle"), Some(0), "the same name, though another holds it");
        assert_eq!(of("PADDLE 2: Beta"), Some(1), "marks and case do not count");
        assert_eq!(of("Relay"), Some(2), "a part of one name");
        assert_eq!(of("Relay 3DS Client"), Some(2), "a name that is a part");
        assert_eq!(of("Paddle 3"), Some(0));
        for undecided in ["Lumen", "", "3DS", "Paddle 2 beta, Relay-3DS"] {
            assert_eq!(of(undecided), None, "{undecided}");
        }
        assert_eq!(by_name(&releases, TITLE, "Paddle"), None, "two of one name");
    }

    #[test]
    fn an_undecided_title_is_the_first_app_that_lists_it() {
        let releases = [app("Other", "v1", "")].into_iter().chain(listing(&["Paddle", "Relay"])).collect::<Vec<_>>();
        let of = |name| release_of(&releases, TITLE, name);
        assert_eq!([of("Relay"), of("Lumen"), of("")], [Some(2), Some(1), Some(1)]);
        assert_eq!(by_name(&releases[..2], TITLE, "Lumen"), None, "a lone app needs no name");
        assert_eq!(release_of(&releases[..2], TITLE, "Lumen"), Some(1));
        assert_eq!(release_of(&releases, TITLE + 0x100, "Paddle"), None);
    }
}
