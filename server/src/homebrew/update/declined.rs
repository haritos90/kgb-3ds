//! The release answered "Not now", remembered beside the download.

use std::io;

use crate::card::{self, app_path};
use crate::platform::Fs;

/// Holds the version whose question was answered Not now.
pub const DECLINED_FILE: &str = app_path!("/update/declined");
/// A version is far shorter.
const MOST_BYTES: u64 = 64;

/// The version answered Not now; none when nothing was.
#[optimize(size)]
pub fn read(fs: &dyn Fs) -> Option<String> {
    card::put_back(fs, DECLINED_FILE).ok()?;
    let bytes = card::read_capped(fs, DECLINED_FILE, MOST_BYTES).ok()?;
    let version = String::from_utf8(bytes).ok()?;
    Some(version.trim().to_string()).filter(|version| !version.is_empty())
}

/// Keeps that `version` was answered Not now.
#[optimize(size)]
pub fn keep(fs: &dyn Fs, version: &str) -> io::Result<()> {
    card::write_whole(fs, DECLINED_FILE, version.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;
    use crate::platform::Fs;

    /// An empty card for the test `name`, apart from others.
    fn card(name: &str) -> HostFs {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/update-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        let fs = HostFs::new(&root).unwrap();
        card::ensure_dirs(&fs, super::super::UPDATE_DIR).unwrap();
        fs
    }

    #[test]
    fn a_kept_version_reads_back_and_the_newest_replaces_it() {
        let fs = card("declined-reads");
        assert_eq!(read(&fs), None);
        keep(&fs, "0.35.0").unwrap();
        assert_eq!(read(&fs).as_deref(), Some("0.35.0"));
        keep(&fs, "0.36.1").unwrap();
        assert_eq!(read(&fs).as_deref(), Some("0.36.1"));
        fs.rename(DECLINED_FILE, &card::aside_path(DECLINED_FILE)).unwrap();
        assert_eq!(read(&fs).as_deref(), Some("0.36.1"), "after a save cut short");
    }

    #[test]
    fn a_blank_or_oversized_file_names_nothing() {
        let fs = card("declined-blank");
        for bytes in [b"  \n".to_vec(), vec![b'1'; 65], vec![0xFF, 0xFE]] {
            card::write_whole(&fs, DECLINED_FILE, &bytes).unwrap();
            assert_eq!(read(&fs), None);
        }
    }

    #[test]
    fn discarding_the_release_forgets_the_answer_and_leaves_no_folder() {
        let fs = card("declined-discard");
        keep(&fs, "0.35.0").unwrap();
        super::super::discard(&fs);
        assert_eq!(read(&fs), None);
        assert!(fs.stat(super::super::UPDATE_DIR).is_err());
    }
}
