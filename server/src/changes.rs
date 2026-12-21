//! The release notes embedded in the app, newest version first.

use miniz_oxide::inflate::decompress_to_vec;

use crate::VERSION;
use crate::version::Version;

/// The newest sections of `CHANGES.md`, deflated by the build.
const PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/changes.deflate"));
const SECTION_MARK: &str = "## ";
const NOTE_MARK: &str = "- ";

/// One version's notes.
#[derive(Debug, PartialEq, Eq)]
pub struct Section<'a> {
    pub version: &'a str,
    pub notes: Vec<&'a str>,
}

/// The sections of `text`, in file order.
pub fn sections(text: &str) -> Vec<Section<'_>> {
    let mut found: Vec<Section> = Vec::new();
    for line in text.lines().map(str::trim_end) {
        if let Some(version) = line.strip_prefix(SECTION_MARK) {
            found.push(Section { version: version.trim(), notes: Vec::new() });
        } else if let (Some(note), Some(last)) = (line.strip_prefix(NOTE_MARK), found.last_mut()) {
            last.notes.push(note.trim());
        }
    }
    found
}

/// Sections after `from` up to `to`; unknown `from`, the newest.
pub fn since(text: &str, from: Option<Version>, to: Version) -> Vec<Section<'_>> {
    let mut upto = sections(text)
        .into_iter()
        .filter(|section| Version::parse(section.version).is_some_and(|version| version <= to));
    match from {
        Some(from) => {
            upto.take_while(|section| Version::parse(section.version).is_some_and(|version| version > from)).collect()
        }
        None => upto.next().into_iter().collect(),
    }
}

/// The notes the app carries, unpacked; empty if damaged.
pub fn unpack() -> String {
    decompress_to_vec(PACKED).ok().and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default()
}

/// What `text` says is new since `from`, up to now.
pub fn news<'a>(text: &'a str, from: &str) -> Vec<Section<'a>> {
    let to = Version::parse(VERSION).unwrap_or_default();
    since(text, Version::parse(from), to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changes\n\n## 0.3.0\n\n- Three\n- Also three\n\n## 0.2.0\n\n- Two\n\n## 0.1.0\n\n- One\n";

    fn versions<'a>(list: &[Section<'a>]) -> Vec<&'a str> {
        list.iter().map(|section| section.version).collect()
    }

    #[test]
    fn sections_keep_their_notes() {
        let found = sections(SAMPLE);
        assert_eq!(versions(&found), ["0.3.0", "0.2.0", "0.1.0"]);
        assert_eq!(found[0].notes, ["Three", "Also three"]);
    }

    #[test]
    fn since_lists_versions_after_from_up_to_the_current() {
        let at = |text| Version::parse(text);
        let to = at("0.3.0").unwrap_or_default();
        assert_eq!(versions(&since(SAMPLE, at("0.1.0"), to)), ["0.3.0", "0.2.0"]);
        assert_eq!(versions(&since(SAMPLE, at("0.2.5"), to)), ["0.3.0"]);
        assert_eq!(versions(&since(SAMPLE, at("0.0.1"), at("0.2.0").unwrap_or_default())), ["0.2.0", "0.1.0"]);
        assert!(since(SAMPLE, at("0.3.0"), to).is_empty());
    }

    #[test]
    fn an_unknown_start_gives_the_newest_alone() {
        let to = Version::parse("0.3.0").unwrap_or_default();
        assert_eq!(versions(&since(SAMPLE, None, to)), ["0.3.0"]);
    }

    #[test]
    fn the_embedded_notes_end_with_the_current_version() {
        let text = unpack();
        assert!(text.starts_with(SECTION_MARK), "only sections are packed");
        let found = news(&text, "0.0.0");
        assert!(!found.is_empty() && found.len() <= 10);
        assert_eq!(found.len(), sections(&text).len());
        assert_eq!(found.first().map(|section| section.version), Some(VERSION));
    }
}
