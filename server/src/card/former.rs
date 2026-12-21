//! The app's former ids, and what they named.

use super::dirs;
use crate::paths;

/// The ids the app had before, newest first.
pub const IDS: [&str; 2] = ["hub3d", "3dserver"];

/// The app's folder when its id was `id`.
pub fn folder(id: &str) -> String {
    paths::join(dirs::HOMEBREW, id)
}

/// Whether `id` is one the app had before.
pub fn is_former(id: &str) -> bool {
    IDS.iter().any(|former| paths::is_same(id, former))
}

/// Where `path`, inside a former app folder, lies in today's.
pub fn in_app_folder(path: &str) -> Option<String> {
    let mut steps = path.strip_prefix('/')?.splitn(3, '/');
    let (launcher, id) = (steps.next()?, steps.next()?);
    let is_launcher = dirs::HOMEBREW.strip_prefix('/').is_some_and(|own| paths::is_same(launcher, own));
    (is_launcher && is_former(id))
        .then(|| steps.next().map_or_else(|| dirs::APP.into(), |rest| paths::join(dirs::APP, rest)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card;

    #[test]
    fn todays_id_is_not_a_former_one() {
        assert!(!is_former(crate::ID) && IDS.iter().all(|id| folder(id) != dirs::APP));
    }

    #[test]
    fn a_path_in_a_former_folder_lies_in_todays_in_any_case() {
        for id in IDS {
            let old = folder(id);
            assert_eq!(in_app_folder(&old).as_deref(), Some(dirs::APP));
            let deep = format!("{}/undo/4/0", old.to_uppercase());
            assert_eq!(in_app_folder(&deep), Some(format!("{}/undo/4/0", dirs::APP)));
        }
        let (elsewhere, longer) = (format!("/roms/{}/x", IDS[0]), format!("{}x", folder(IDS[0])));
        for path in ["/", "/3ds", dirs::APP, "/3ds/other/x", &elsewhere, &longer] {
            assert_eq!(in_app_folder(path), None, "{path}");
        }
    }

    #[test]
    fn marks_made_under_a_former_id_still_come_off() {
        let settings = paths::join(dirs::APP, "settings.ini");
        for id in IDS {
            for mark in ["old", "copy", "rename"] {
                let marked = format!(".SecureInfo_A.{}-{mark}", id.to_uppercase());
                assert!(card::peeled(&marked).any(|name| name == ".SecureInfo_A"), "{marked}");
            }
            assert!(card::is_left_by(&paths::join(dirs::APP, &format!(".settings.ini.{id}-old")), &settings));
            assert!(!card::is_left_by(&paths::join(dirs::APP, &format!(".settings.ini.{id}-copy")), &settings));
        }
        assert!(card::peeled(".SecureInfo_A.ftpd-old").all(|name| name != ".SecureInfo_A"));
        assert!(!card::is_left_by(&paths::join(dirs::APP, ".settings.ini.ftpd-old"), &settings));
    }
}
