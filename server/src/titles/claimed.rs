//! Which app a title is when several list its ID.

use super::{Family, rows};
use crate::homebrew::Release;
use crate::homebrew::standing::{self, lists_title};
use crate::version::Version;

/// Shorter names are part of too many others.
const PART_MIN: usize = 4;

/// The letters and digits of `name`, whatever their case.
fn plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for letter in name.chars() {
        if letter.is_alphanumeric() {
            out.extend(letter.to_lowercase());
        }
    }
    out
}

/// The words' first letters in `name`; numbers stay whole.
fn initials(name: &str) -> String {
    let mut out = String::new();
    for word in name.split(|letter: char| !letter.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        if word.bytes().all(|byte| byte.is_ascii_digit()) {
            out.push_str(word);
        } else if let Some(first) = word.chars().next() {
            out.extend(first.to_lowercase());
        }
    }
    out
}

/// `name` without a version at its end.
fn unversioned(name: &str) -> &str {
    let is_version =
        |word: &str| word.trim_start_matches(['v', 'V']).starts_with(|letter: char| letter.is_ascii_digit());
    match name.trim_end().rsplit_once(' ') {
        Some((rest, last)) if is_version(last) => rest,
        _ => name,
    }
}

/// Whether both have the same letters and digits.
pub fn is_same(one: &str, other: &str) -> bool {
    plain(one) == plain(other)
}

/// Whether one holds the other, versions aside, or its initials.
fn is_akin(one: &str, other: &str) -> bool {
    let holds = |whole: &str, name: &str| {
        let part = plain(unversioned(name));
        part.len() >= PART_MIN && whole.contains(&part)
    };
    let starts = |whole: &str, name: &str| {
        let short = initials(name);
        short.len() >= PART_MIN && whole.starts_with(&short)
    };
    let (first, second) = (plain(one), plain(other));
    first == second || holds(&first, other) || holds(&second, one) || starts(&first, other) || starts(&second, one)
}

/// Whether a title's `name` may be of the app.
pub fn may_be(name: &str, app: &str, called: &[String]) -> bool {
    is_akin(app, name) || called.iter().any(|own| is_akin(own, name))
}

/// Whether `name` is of another app than `release`.
fn is_strange(release: &Release, name: &str) -> bool {
    let is_told = !release.called.is_empty() && !plain(name).is_empty();
    is_told && !may_be(name, &release.name, &release.called)
}

/// How `told` matches a release name against a title.
#[derive(Clone, Copy)]
enum Match {
    Exact,
    Same,
    Akin,
}

impl Match {
    fn matches(self, own: &str, name: &str) -> bool {
        match self {
            Match::Exact => own == name,
            Match::Same => is_same(own, name),
            Match::Akin => is_akin(own, name),
        }
    }
}

/// The only one of `apps` that `rule` finds in `name`.
fn told(releases: &[Release], apps: &[usize], name: &str, rule: Match) -> Option<usize> {
    let mut found = None;
    for &at in apps {
        let release = &releases[at];
        if rule.matches(&release.name, name) || release.called.iter().any(|own| rule.matches(own, name)) {
            if found.is_some() {
                return None;
            }
            found = Some(at);
        }
    }
    found
}

/// Whether the newest `release` is older than `installed`.
fn is_older(release: &Release, installed: Version) -> bool {
    let newest = release.packed.map(Version::of_title).or_else(|| standing::comparable(&release.version));
    newest.is_some_and(|newest| newest < installed)
}

/// The app that a title's own `name` and `number` tell.
pub fn release_of(releases: &[Release], id: u64, name: &str, number: u16) -> Option<usize> {
    let may_list = |release: &Release| lists_title(release, id) && !is_strange(release, name);
    let listing: Vec<usize> = (0..releases.len()).filter(|at| may_list(&releases[*at])).collect();
    if listing.len() < 2 {
        return listing.first().copied();
    }
    let by_name = |rule| told(releases, &listing, name, rule);
    by_name(Match::Exact).or_else(|| by_name(Match::Same)).or_else(|| {
        // No console has a version that its app never had.
        let installed = Version::of_title(number);
        let (older, left): (Vec<usize>, Vec<usize>) =
            listing.iter().partition(|at| is_older(&releases[**at], installed));
        let left = if left.is_empty() { older } else { left };
        told(releases, &left, name, Match::Akin).or_else(|| left.first().copied())
    })
}

/// The app that an installed `title` tells.
pub fn named(releases: &[Release], title: &Family) -> Option<usize> {
    release_of(releases, title.id, title.own_name().unwrap_or_default(), rows::installed(title))
}

/// Whether `title` tells another app than the one at `at`.
pub fn is_anothers(releases: &[Release], at: usize, title: &Family) -> bool {
    named(releases, title).map_or_else(|| lists_title(&releases[at], title.id), |found| found != at)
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

    /// `app` whose package is called `called`.
    fn packed(app: &str, called: &str) -> Release {
        Release { called: Box::new([called.into()]), ..listing(&[app]).remove(0) }
    }

    #[test]
    fn a_title_of_another_name_is_not_the_app_that_lists_its_id() {
        let of = |app: &str, called: &str, name: &str| release_of(&[packed(app, called)], TITLE, name, 0).is_some();
        for (app, called, name) in [
            ("Relay-3DS", "Relay", "Relay"),
            ("JQTM", "JQ's Theme Maker", "JQ\u{2019}s theme maker"),
            ("ABC-NH", "ABC", "ABC"),
            ("MKXT-7 Loader", "MKXT-7 Loader", "More Karts X Tracks - 7"),
            ("Atlas", "3DS Charts 2.3", "3DS Charts 2.1"),
            ("Atlas", "Charts v2.2", "Charts"),
            ("Relay-3DS", "Relay", ""),
            ("Relay-3DS", "Relay", "\u{2606}"),
        ] {
            assert!(of(app, called, name), "{name} is {app}");
        }
        for (app, called, name) in [
            ("Atlas", "3DS Charts 2.3", "3DS 2.3"),
            ("Relay-3DS", "Relay", "Lumen 3DS"),
            ("ABC-NH", "ABC", "ABD"),
            ("MKXT-7 Loader", "MKXT-7", "More Karts"),
        ] {
            assert!(!of(app, called, name), "{name} is not {app}");
        }
        assert!(release_of(&listing(&["Relay"]), TITLE, "Lumen", 0).is_some(), "no package told its name");
    }

    #[test]
    fn the_names_of_packages_tell_apart_what_the_listed_names_do_not() {
        let releases =
            [packed("Paddle", "Paddle"), packed("Paddle 1.3 beta", "Pad dle"), packed("Cam Viewer", "Web Eye")];
        let of = |name| release_of(&releases, TITLE, name, 0);
        assert_eq!([of("Paddle"), of("Pad dle"), of("Web Eye")], [Some(0), Some(1), Some(2)]);
        assert_eq!([of("PADDLE"), of("Lumen")], [Some(0), None], "both are called so; none is");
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
