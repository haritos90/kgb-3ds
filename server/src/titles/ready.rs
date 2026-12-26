//! Whether an app that is a DS-type title can start.

use super::Family;
use crate::ds::twilight::{self, MENU_PROGRAM};
use crate::failure::Failure;
use crate::homebrew::known::TWILIGHT_TITLE;
use crate::platform::Fs;
use crate::state::{Note, State};

/// How such an app stands on this console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    /// Its files are on the card, without its title.
    NoTitle,
    /// Its title is installed, the program it starts is gone.
    NoFiles,
    /// The card did not tell whether that program is there.
    Unknown,
}

impl Readiness {
    /// Its name in answers.
    pub const fn key(self) -> &'static str {
        match self {
            Readiness::Ready => "ready",
            Readiness::NoTitle => "title_missing",
            Readiness::NoFiles => "files_missing",
            Readiness::Unknown => "unknown",
        }
    }

    /// Whether only another install makes it start.
    pub const fn is_broken(self) -> bool {
        matches!(self, Readiness::NoTitle | Readiness::NoFiles)
    }
}

/// Fails when the card lacks the program `title` starts.
pub fn check(title: u64, fs: &dyn Fs) -> Result<(), Failure> {
    let readiness = Programs::of([title], fs).readiness(title);
    if readiness == Some(Readiness::NoFiles) { Err(Failure::TwilightFilesMissing) } else { Ok(()) }
}

/// The programs on the card that DS-type titles start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Programs {
    /// Whether TWiLight Menu++'s is there, once asked.
    twilight: Option<Result<bool, Failure>>,
}

impl Programs {
    pub fn read(fs: &dyn Fs) -> Programs {
        Programs { twilight: Some(twilight::has_menu(fs)) }
    }

    /// As `read`, asking only for what `titles` start.
    pub fn of(titles: impl IntoIterator<Item = u64>, fs: &dyn Fs) -> Programs {
        if titles.into_iter().any(|title| title == TWILIGHT_TITLE) { Programs::read(fs) } else { Programs::default() }
    }

    /// Logs why the card did not tell, unless `before` did.
    pub fn log(self, state: &State, before: Programs) {
        let failure = |programs: Programs| programs.twilight.and_then(Result::err);
        if let Some(cause) = failure(self).filter(|_| failure(before).is_none()) {
            state.log(Note::view_failed(MENU_PROGRAM, cause));
        }
    }

    /// The installed `title`'s; none until its program was looked for.
    pub fn readiness(self, title: u64) -> Option<Readiness> {
        let looked = self.twilight.filter(|_| title == TWILIGHT_TITLE)?;
        Some(match looked {
            Ok(true) => Readiness::Ready,
            Ok(false) => Readiness::NoFiles,
            Err(_) => Readiness::Unknown,
        })
    }

    /// Tells it of every family.
    pub fn apply(self, families: &mut [Family]) {
        for family in families {
            family.readiness = self.readiness(family.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::config::Settings;
    use crate::files::tripwire::{Act, Op, Snag};
    use crate::host::HostFs;

    fn card(name: &str) -> (PathBuf, HostFs) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/ready-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("_nds/TWiLightMenu")).unwrap();
        (root.clone(), HostFs::new(&root).unwrap())
    }

    #[test]
    fn a_ds_type_app_stands_as_its_files_and_its_console_say() {
        let (root, fs) = card("files");
        let (game, own, other) = (0x0004_0000_0009_9900, 0x0004_8005_4843_4841, 0x0004_8004_4C4E_5400);
        let told = |title: u64| Programs::read(&fs).readiness(title);
        assert_eq!((told(game), told(own)), (None, None), "no DS-type app of the user");
        assert_eq!((told(TWILIGHT_TITLE), told(other)), (Some(Readiness::NoFiles), None), "whose files are known");
        let program = root.join("_nds/TWiLightMenu/main.srldr");
        std::fs::write(&program, [0; 100]).unwrap();
        assert_eq!(told(TWILIGHT_TITLE), Some(Readiness::NoFiles), "cut short");
        std::fs::write(&program, vec![0; 20 << 10]).unwrap();
        assert_eq!(told(TWILIGHT_TITLE), Some(Readiness::Ready));
        std::fs::remove_file(&program).unwrap();
        assert_eq!(told(TWILIGHT_TITLE), Some(Readiness::NoFiles), "deleted since");
    }

    #[test]
    fn the_card_is_asked_only_for_what_a_listed_title_starts() {
        let looks = Arc::new(AtomicUsize::new(0));
        let counted = looks.clone();
        let at = Box::new(move |op: Op| {
            counted.fetch_add(usize::from(matches!(op, Op::Stat(_))), Ordering::Relaxed);
            None
        });
        let fs = Snag { inner: card("asked").1, state: State::new(Settings::default()), at };
        let asked = |titles: &[u64]| {
            let programs = Programs::of(titles.iter().copied(), &fs);
            (looks.swap(0, Ordering::Relaxed), programs.readiness(TWILIGHT_TITLE).map(Readiness::key))
        };
        assert_eq!(asked(&[0x0004_0000_0009_9900, 0x0004_8004_4C4E_5400]), (0, None));
        assert_eq!(asked(&[0x0004_0000_0009_9900, TWILIGHT_TITLE]), (1, Some("files_missing")));
    }

    #[test]
    fn a_card_that_fails_to_tell_is_logged_once_and_told_as_unknown() {
        let state = State::new(Settings::default());
        let at = Box::new(|op: Op| matches!(op, Op::Stat(path) if path == MENU_PROGRAM).then_some(Act::Fail));
        let fs = Snag { inner: card("failing").1, state: state.clone(), at };
        let failed = Programs::read(&fs);
        let told = |programs: Programs| programs.readiness(TWILIGHT_TITLE).map(|told| (told.key(), told.is_broken()));
        assert_eq!((told(failed), told(Programs::default())), (Some(("unknown", false)), None), "never asked");
        let locale = lang::Language::DEFAULT.locale();
        let lines =
            || -> Vec<String> { state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect()) };
        failed.log(&state, Programs::default());
        let first = lines();
        assert!(first.len() == 1 && first[0].starts_with(&format!("VIEW {MENU_PROGRAM}: ")), "{first:?}");
        failed.log(&state, failed);
        Programs::read(&fs.inner).log(&state, Programs::default());
        assert_eq!(lines(), first, "told once, and a card that tells is no failure");
    }
}
