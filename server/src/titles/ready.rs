//! Whether an app that is a DS-type title can start.

use super::Family;
use crate::ds::twilight;
use crate::homebrew::known::TWILIGHT_TITLE;
use crate::platform::Fs;
use crate::title_id::Kind;

/// How such an app stands on this console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    /// Its files are on the card, without its title.
    NoTitle,
    /// Its title is installed, the program it starts is gone.
    NoFiles,
}

impl Readiness {
    /// Its name in answers.
    pub const fn key(self) -> &'static str {
        match self {
            Readiness::Ready => "ready",
            Readiness::NoTitle => "title_missing",
            Readiness::NoFiles => "files_missing",
        }
    }

    /// Whether only another install makes it start.
    pub const fn is_broken(self) -> bool {
        matches!(self, Readiness::NoTitle | Readiness::NoFiles)
    }
}

/// The programs on the card that DS-type titles start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Programs {
    lacks_twilight: bool,
}

impl Programs {
    pub fn read(fs: &dyn Fs) -> Programs {
        // A card that fails to tell says nothing against it.
        Programs { lacks_twilight: matches!(twilight::has_menu(fs), Ok(false)) }
    }

    /// The installed `title`'s; none unless a DS-type app.
    pub fn readiness(self, title: u64) -> Option<Readiness> {
        let lacks_files = title == TWILIGHT_TITLE && self.lacks_twilight;
        (Kind::of(title) == Kind::DsiWare).then_some(if lacks_files { Readiness::NoFiles } else { Readiness::Ready })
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

    use super::*;
    use crate::host::HostFs;

    #[test]
    fn a_ds_type_app_stands_as_its_files_and_its_console_say() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/ready-unit");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("_nds/TWiLightMenu")).unwrap();
        let fs = HostFs::new(&root).unwrap();
        let (game, own, other) = (0x0004_0000_0009_9900, 0x0004_8005_4843_4841, 0x0004_8004_4C4E_5400);
        let told = |title: u64| Programs::read(&fs).readiness(title);
        assert_eq!((told(game), told(own)), (None, None), "no DS-type app of the user");
        assert_eq!((told(TWILIGHT_TITLE), told(other)), (Some(Readiness::NoFiles), Some(Readiness::Ready)));
        let program = root.join("_nds/TWiLightMenu/main.srldr");
        std::fs::write(&program, [0; 100]).unwrap();
        assert_eq!(told(TWILIGHT_TITLE), Some(Readiness::NoFiles), "cut short");
        std::fs::write(&program, vec![0; 20 << 10]).unwrap();
        assert_eq!(told(TWILIGHT_TITLE), Some(Readiness::Ready));
        std::fs::remove_file(&program).unwrap();
        assert_eq!(told(TWILIGHT_TITLE), Some(Readiness::NoFiles), "deleted since");
    }
}
