//! Which app a title is when several list its ID.

use crate::homebrew::Release;
use crate::homebrew::standing::{self, lists_title};
use crate::version::Version;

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

/// The only one of `apps` that `is_it` finds in `name`.
fn told(releases: &[Release], apps: &[usize], name: &str, is_it: fn(&str, &str) -> bool) -> Option<usize> {
    let mut found = apps.iter().copied().filter(|at| is_it(&plain(&releases[*at].name), name));
    found.next().filter(|_| found.next().is_none())
}

/// Whether the newest `release` is older than `installed`.
fn is_older(release: &Release, installed: Version) -> bool {
    let newest = release.packed.map(Version::of_title).or_else(|| standing::comparable(&release.version));
    newest.is_some_and(|newest| newest < installed)
}

/// The app that a title's name and `number` tell.
pub fn release_of(releases: &[Release], id: u64, name: &str, number: u16) -> Option<usize> {
    let listing: Vec<usize> = (0..releases.len()).filter(|at| lists_title(&releases[*at], id)).collect();
    if listing.len() < 2 {
        return listing.first().copied();
    }
    let name = plain(name);
    told(releases, &listing, &name, |own, name| own == name).or_else(|| {
        // No console has a version that its app never had.
        let installed = Version::of_title(number);
        let (older, left): (Vec<usize>, Vec<usize>) =
            listing.iter().partition(|at| is_older(&releases[**at], installed));
        let left = if left.is_empty() { older } else { left };
        told(releases, &left, &name, is_part).or_else(|| left.first().copied())
    })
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
        let of = |name| release_of(&releases[..3], TITLE, name, 0);
        assert_eq!(of("Paddle"), Some(0), "the same name, though another holds it");
        assert_eq!(of("PADDLE 2: Beta"), Some(1), "marks and case do not count");
        assert_eq!(of("Relay"), Some(2), "a part of one name");
        assert_eq!(of("Relay 3DS Client"), Some(2), "a name that is a part");
        for undecided in ["Lumen", "", "3DS", "Paddle 2 beta, Relay-3DS"] {
            assert_eq!(of(undecided), Some(0), "{undecided}: the first");
        }
        assert_eq!(release_of(&releases[2..], TITLE, "Paddle", 0), Some(1));
    }

    #[test]
    fn a_title_newer_than_an_app_ever_was_is_another() {
        let numbered = |name, version, packed| Release { version, packed, ..listing(&[name]).remove(0) };
        let own = numbered("Paddle", "v1.30".into(), None);
        let fork = numbered("Paddle (new fork)", "v2.1".into(), Some(2 << 10 | 1 << 4));
        let releases = [own.clone(), fork.clone()];
        let of = |name, number| release_of(&releases, TITLE, name, number);
        let [last, older, newest] = [1 << 10 | 30 << 4, 2 << 10, 2 << 10 | 1 << 4];
        assert_eq!([of("Paddle for 3DS", older), of("Paddle for 3DS", newest), of("", older)], [Some(1); 3]);
        assert_eq!([of("Paddle for 3DS", last), of("", last), of("", 0)], [Some(0); 3], "the first app had it");
        assert_eq!(of("Paddle", newest), Some(0), "a whole name goes first");
        assert_eq!([of("Paddle for 3DS", newest + 1), of("", newest + 1)], [Some(0); 2], "above both: neither is out");
        // Without a number to compare, an app stays in.
        let unnumbered = numbered("Relay", "beta 7".into(), None);
        assert_eq!(release_of(&[unnumbered, fork.clone()], TITLE, "", older), Some(0));
        // The package's number goes before the version's name.
        let packed = Release { packed: Some(older), ..own };
        assert_eq!(release_of(&[packed, fork], TITLE, "", older), Some(0));
    }

    #[test]
    fn a_title_of_one_app_or_none_needs_no_name() {
        let releases = [app("Other", "v1", "")].into_iter().chain(listing(&["Paddle"])).collect::<Vec<_>>();
        let of = |id| release_of(&releases, id, "Lumen", 9 << 10);
        assert_eq!((of(TITLE), of(TITLE + 0x100)), (Some(1), None));
    }
}
