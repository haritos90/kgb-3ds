//! Where an app's installed version lives, as the table says.

/// How the installed version is found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    /// The installed title's own version.
    #[default]
    Title,
    /// What the running Luma3DS reports.
    Luma,
    /// A FIRM payload on the card.
    Firm,
    /// A file's text after a marker.
    File,
}

const LUMA: &str = "luma";
const FIRM: &str = "firm";
const FILE: &str = "file";

impl How {
    pub(super) fn parse(text: &str) -> How {
        match text {
            LUMA => How::Luma,
            FIRM => How::Firm,
            FILE => How::File,
            _ => How::Title,
        }
    }

    pub(super) fn text(self) -> &'static str {
        match self {
            How::Title => "",
            How::Luma => LUMA,
            How::Firm => FIRM,
            How::File => FILE,
        }
    }
}

/// An app's version source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub how: How,
    /// Paths; `*.firm` stands for a folder's files.
    pub places: Vec<String>,
    /// The text before the version; empty goes by the day.
    pub marker: String,
}

/// A place: a path, or a folder's files by extension.
pub enum Place<'a> {
    Path(&'a str),
    Files { folder: &'a str, suffix: &'a str },
}

const ANY: char = '*';

impl Place<'_> {
    pub fn parse(place: &str) -> Place<'_> {
        let (folder, name) = place.rsplit_once('/').unwrap_or(("", place));
        match name.strip_prefix(ANY) {
            Some(suffix) => Place::Files { folder: if folder.is_empty() { "/" } else { folder }, suffix },
            None => Place::Path(place),
        }
    }
}

/// Whether `name` ends with `suffix`, in any case.
pub fn has_suffix(name: &str, suffix: &str) -> bool {
    let (name, suffix) = (name.as_bytes(), suffix.as_bytes());
    name.len() >= suffix.len() && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_a_path_or_a_folders_files() {
        assert!(matches!(Place::parse("/boot.firm"), Place::Path("/boot.firm")));
        assert!(matches!(
            Place::parse("/luma/payloads/*.firm"),
            Place::Files { folder: "/luma/payloads", suffix: ".firm" }
        ));
        assert!(matches!(Place::parse("/*.bin"), Place::Files { folder: "/", suffix: ".bin" }));
    }

    #[test]
    fn suffixes_ignore_case() {
        assert!(has_suffix("x_GodMode9.FIRM", ".firm"));
        assert!(!has_suffix("a.fir", ".firm"));
    }

    #[test]
    fn an_unknown_way_reads_as_the_title() {
        assert_eq!([How::parse("luma"), How::parse("file"), How::parse("x")], [How::Luma, How::File, How::Title]);
        assert_eq!(How::parse(How::Firm.text()), How::Firm);
    }
}
