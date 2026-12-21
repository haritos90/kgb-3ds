//! Conditional requests: entity tags, dates and their checks.

use std::fmt;

use super::Request;
use crate::failure::Failure;
use crate::platform::Entry;

/// What marks an entity tag as weak.
const WEAK_PREFIX: &str = "W/";
/// The tag list that names any current file.
const ANY_TAG: &str = "*";

/// What a file is known by: its tag and date.
#[derive(Clone, Copy, Debug, Default)]
pub struct Validators<'a> {
    pub tag: Option<&'a str>,
    pub modified: Option<&'a str>,
}

/// A file's tag from size and time; none without time.
pub fn etag(entry: &Entry) -> Option<impl fmt::Display + use<>> {
    let size = entry.size;
    entry.mtime.map(|mtime| fmt::from_fn(move |formatter| write!(formatter, "\"{size:x}-{mtime:x}\"")))
}

/// An item of a tag list, weak or not.
fn strong(item: &str) -> &str {
    let item = item.trim();
    item.strip_prefix(WEAK_PREFIX).unwrap_or(item)
}

/// Whether `listed` names `tag`, weak tags included.
fn names_weakly(listed: &str, tag: &str) -> bool {
    listed.split(',').any(|item| strong(item) == tag)
}

/// Whether `listed` names `tag` with a strong tag.
fn names_strongly(listed: &str, tag: &str) -> bool {
    listed.split(',').any(|item| item.trim() == tag)
}

fn is_any(listed: &str) -> bool {
    listed.trim() == ANY_TAG
}

impl Request {
    /// Whether a GET may answer that nothing changed.
    pub fn is_unchanged(&self, known: Validators) -> bool {
        match self.header("if-none-match") {
            Some(listed) => is_any(listed) || known.tag.is_some_and(|tag| names_weakly(listed, tag)),
            None => self.header("if-modified-since").is_some_and(|since| known.modified == Some(since)),
        }
    }

    /// Whether a `Range` still holds: no `If-Range`, or this file's.
    pub fn is_range_current(&self, known: Validators) -> bool {
        self.header("if-range").is_none_or(|value| {
            let is_tag = value.starts_with('"') || value.starts_with(WEAK_PREFIX);
            Some(value) == if is_tag { known.tag } else { known.modified }
        })
    }

    /// Whether only a new file may be written.
    pub fn forbids_replacing(&self) -> bool {
        self.header("if-none-match").is_some_and(is_any)
    }

    /// Whether `Overwrite: F` keeps a destination that exists.
    pub fn forbids_overwrite(&self) -> bool {
        self.header("overwrite").is_some_and(|value| value.eq_ignore_ascii_case("F"))
    }

    /// Why a write's `If-Match` or `If-None-Match` fails, if it does.
    pub fn write_refusal(&self, exists: bool, tag: Option<&str>) -> Option<Failure> {
        let names = |listed: &str, by: fn(&str, &str) -> bool| {
            (exists && is_any(listed)) || tag.is_some_and(|tag| by(listed, tag))
        };
        if self.header("if-match").is_some_and(|listed| !names(listed, names_strongly)) {
            return Some(Failure::FileChanged);
        }
        self.header("if-none-match")
            .is_some_and(|listed| names(listed, names_weakly))
            .then_some(Failure::DestinationExists)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::http_date;

    /// Two days in early 2023, as seconds.
    const DAYS: [u64; 2] = [1_672_531_200, 1_672_617_600];

    fn request(fields: &str) -> Request {
        Request::parse(format!("GET / HTTP/1.1\nHost: h\n{fields}")).unwrap()
    }

    #[test]
    fn tags_compare_weakly_for_reads_and_strongly_for_ranges() {
        let [stamp, later] = DAYS.map(|seconds| http_date(seconds).to_string());
        let known = Validators { tag: Some("\"3-a\""), modified: Some(&stamp) };
        assert!(request("If-None-Match: \"x\", W/\"3-a\"\n").is_unchanged(known));
        assert!(!request(&format!("If-None-Match: \"x\"\nIf-Modified-Since: {stamp}\n")).is_unchanged(known));
        assert!(request(&format!("If-Modified-Since: {stamp}\n")).is_unchanged(known));
        assert!(request("If-Range: \"3-a\"\n").is_range_current(known));
        assert!(!request("If-Range: W/\"3-a\"\n").is_range_current(known));
        assert!(request(&format!("If-Range: {stamp}\n")).is_range_current(known));
        assert!(!request(&format!("If-Range: {later}\n")).is_range_current(known));
        assert!(request("").is_range_current(Validators::default()));
    }

    #[test]
    fn writes_meet_their_preconditions() {
        assert_eq!(request("If-Match: *\n").write_refusal(false, None), Some(Failure::FileChanged));
        assert_eq!(request("If-Match: \"1-1\"\n").write_refusal(true, Some("\"1-2\"")), Some(Failure::FileChanged));
        assert_eq!(request("If-Match: \"1-2\"\n").write_refusal(true, Some("\"1-2\"")), None);
        assert_eq!(request("If-None-Match: *\n").write_refusal(true, None), Some(Failure::DestinationExists));
        assert_eq!(request("If-None-Match: *\n").write_refusal(false, None), None);
        assert!(request("If-None-Match: *\n").forbids_replacing());
        assert!(request("Overwrite: f\n").forbids_overwrite() && !request("Overwrite: T\n").forbids_overwrite());
    }
}
