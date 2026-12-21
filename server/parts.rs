//! Pages put together from the parts their marks name.

#![expect(clippy::panic, reason = "invalid page part stops the build or test")]

use std::fs;
use std::path::Path;

/// A line naming a part, such as `{{part:index.css}}`.
const PART_MARK: &str = "{{part:";
const MARK_END: &str = "}}";

/// The part a line names, after its indent.
fn named(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix(PART_MARK)?.strip_suffix(MARK_END)
}

/// The parts `page` names, in order.
pub fn parts(page: &str) -> Vec<&str> {
    page.lines().filter_map(named).collect()
}

/// `name` in `dir`, each mark replaced by its part, indented.
pub fn assembled(dir: &Path, name: &str) -> String {
    let read = |name: &str| {
        let path = dir.join(name);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    };
    let page = read(name);
    let mut out = String::with_capacity(page.len());
    for line in page.split_inclusive('\n') {
        let Some(part) = named(line.trim_end()) else {
            out.push_str(line);
            continue;
        };
        let indent = &line[..line.len() - line.trim_start().len()];
        for part_line in read(part).split_inclusive('\n') {
            if part_line.trim().is_empty() {
                out.push_str(part_line);
            } else {
                out.push_str(indent);
                out.push_str(part_line);
            }
        }
    }
    out
}
