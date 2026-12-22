//! Folder words in the table's paths, as Universal-Updater writes them.

use crate::card::dirs;
use crate::paths;

/// Where a homebrew app's `.3dsx` files go.
const HOMEBREW: &str = "%3DSX%";
/// Each word's folder; DS files go to the root.
const WORDS: [(&str, &str); 3] = [(HOMEBREW, dirs::HOMEBREW), ("%NDS%", ""), ("%FIRM%", dirs::PAYLOADS)];
/// Starts a word.
const WORD_MARK: char = '%';

/// Whether `file` is absolute or led by a word.
pub fn is_path(file: &str) -> bool {
    file.starts_with(['/', WORD_MARK])
}

/// The card path `file` names; none for an unknown word.
pub fn card_path(file: &str) -> Option<String> {
    let worded = WORDS.iter().find_map(|(word, folder)| Some(format!("{folder}{}", file.strip_prefix(word)?)));
    let path = worded.unwrap_or_else(|| file.to_string());
    path.starts_with('/').then(|| paths::normalize(&path)).flatten()
}

/// `file`'s name when it goes to the homebrew folder.
pub fn homebrew_name(file: &str) -> Option<&str> {
    let inside = file.strip_prefix(HOMEBREW).or_else(|| file.strip_prefix(dirs::HOMEBREW))?;
    Some(paths::name(inside)).filter(|name| !name.is_empty() && inside.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_word_names_its_folder() {
        let cases = [
            ("%3DSX%/Checkpoint.3dsx", Some("/3ds/Checkpoint.3dsx")),
            ("%NDS%/ftpd.nds", Some("/ftpd.nds")),
            ("%FIRM%/GodMode9.firm", Some("/luma/payloads/GodMode9.firm")),
            ("/luma/plugins/default.3gx", Some("/luma/plugins/default.3gx")),
            ("%3DSX%/Snake2DS/", Some("/3ds/Snake2DS")),
            ("%ARCHIVE_DEFAULT%/x.zip", None),
            ("relative.3dsx", None),
            ("/a/../b", None),
        ];
        for (file, path) in cases {
            assert_eq!(card_path(file).as_deref(), path, "{file}");
        }
        assert!(is_path("%NDS%/x.nds") && is_path("/boot.firm") && !is_path("x.3dsx") && !is_path(""));
    }

    #[test]
    fn only_the_homebrew_folder_gives_names() {
        assert_eq!(homebrew_name("%3DSX%/ftpd.3dsx"), Some("ftpd.3dsx"));
        assert_eq!(homebrew_name("/3ds/Checkpoint.3dsx"), Some("Checkpoint.3dsx"));
        assert_eq!(homebrew_name("%3DSX%/Snake2DS/"), None);
        for other in ["/boot.3dsx", "%NDS%/ftpd.nds", "%3DSXX%/a.3dsx", "/3dsx/a.3dsx"] {
            assert_eq!(homebrew_name(other), None, "{other}");
        }
    }
}
