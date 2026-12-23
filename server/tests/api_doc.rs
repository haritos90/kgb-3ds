//! API.md names every registered route and every failure code.

#![expect(clippy::expect_used, reason = "a failure here fails the test")]

use std::collections::{BTreeMap, BTreeSet};

use server::card::dirs;
use server::paths;
use server::storage::KEPT_FILES;

const GUIDE: &str = include_str!("../../API.md");
/// The route table's source; its module is private.
const TABLE_SOURCE: &str = include_str!("../src/routes.rs");
const FAILURES: &str = include_str!("../failures.tsv");
const KEPT_ROW: &str = "| The app's own state files in `/3ds/kgb/` (";

const TABLE_START: &str = "pub(crate) const ROUTES: &[Route] = &[";
const TABLE_END: &str = "\n];";
/// The method words a request line holds.
const METHODS: [&str; 13] = [
    "GET",
    "HEAD",
    "PUT",
    "POST",
    "DELETE",
    "OPTIONS",
    "MKCOL",
    "MOVE",
    "COPY",
    "PROPFIND",
    "PROPPATCH",
    "LOCK",
    "UNLOCK",
];
/// The mark that stands for any value in braces.
const ANY_VALUE: &str = "{}";

#[expect(clippy::panic, reason = "test helper fails the test")]
fn unreadable(text: &str) -> ! {
    panic!("api_doc.rs cannot read `{text}` in the route table: teach it this shape or write the route as the others")
}

/// A call's arguments, split at its own commas.
fn call_arguments(call: &str) -> Vec<&str> {
    let body = &call[call.find('(').unwrap_or_else(|| unreadable(call)) + 1..];
    let (mut depth, mut is_quoted, mut start) = (0usize, false, 0);
    let mut found = Vec::new();
    for (at, character) in body.char_indices() {
        match character {
            '"' => is_quoted = !is_quoted,
            '(' | '[' if !is_quoted => depth += 1,
            ')' | ']' if !is_quoted && depth == 0 => {
                found.push(body[start..at].trim());
                return found;
            }
            ')' | ']' if !is_quoted => depth -= 1,
            ',' if !is_quoted && depth == 0 => {
                found.push(body[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    unreadable(call)
}

/// The words of a method list or a constant.
fn method_words(expression: &str, constants: &BTreeMap<&str, Vec<String>>) -> Vec<String> {
    let Some(list) = expression.strip_prefix("&[") else {
        return constants.get(expression).cloned().unwrap_or_else(|| unreadable(expression));
    };
    let word = |item: &str| {
        let variant = item.trim().strip_prefix("Method::").unwrap_or_else(|| unreadable(item));
        let word = variant.to_uppercase();
        assert!(METHODS.contains(&word.as_str()), "`{item}` is no method of the guide's list");
        word
    };
    list.trim_end_matches(']').split(',').map(word).collect()
}

/// The method constants of the source.
fn method_constants(source: &str) -> BTreeMap<&str, Vec<String>> {
    let lines = source.lines().filter(|line| line.starts_with("const ") && line.contains(": &[Method] = "));
    let mut found = BTreeMap::new();
    for line in lines {
        let name = line["const ".len()..].split(':').next().unwrap_or_else(|| unreadable(line));
        let list = line.split_once("= ").map_or_else(|| unreadable(line), |(_, list)| list.trim_end_matches(';'));
        found.insert(name, method_words(list, &BTreeMap::new()));
    }
    found
}

/// A route's path as the guide writes it.
fn guide_path(constructor: &str, arguments: &[&str]) -> String {
    let name = |argument: &str| argument.trim_matches('"').to_string();
    match (constructor, arguments) {
        ("api", [api_name, ..]) => format!("/:api/{}", name(api_name)),
        ("new", [_, pattern, ..]) => match pattern.split_once('(') {
            Some(("Pattern::Name", rest)) => format!("/:api/{}", name(rest.trim_end_matches(')'))),
            Some(("Pattern::Prefix", rest)) => format!("/:api/{}{ANY_VALUE}", name(rest.trim_end_matches(')'))),
            Some(("Pattern::Any", _)) => format!("/{ANY_VALUE}"),
            _ => unreadable(pattern),
        },
        ("files", _) => format!("/{ANY_VALUE}"),
        _ => unreadable(constructor),
    }
}

/// Every registered route as `METHOD /path`.
fn registered_routes() -> BTreeSet<String> {
    let start = TABLE_SOURCE.find(TABLE_START).expect("the route table moved: teach api_doc.rs where it is");
    let table = &TABLE_SOURCE[start + TABLE_START.len()..];
    let table = &table[..table.find(TABLE_END).expect("the route table has no end")];
    let uncommented: String = table.lines().filter(|line| !line.trim_start().starts_with("//")).collect();
    let constants = method_constants(TABLE_SOURCE);
    let mut found = BTreeSet::new();
    for route in uncommented.split("Route::").skip(1) {
        let constructor = route.split('(').next().unwrap_or_else(|| unreadable(route));
        let arguments = call_arguments(route);
        let methods = match (constructor, arguments.as_slice()) {
            ("api", [_, methods, ..]) | ("new" | "files", [methods, ..]) => method_words(methods, &constants),
            _ => unreadable(route),
        };
        let path = guide_path(constructor, &arguments);
        found.extend(methods.into_iter().map(|method| format!("{method} {path}")));
    }
    assert!(!found.is_empty(), "api_doc.rs read no route from the table");
    found
}

/// The guide's lines with numbers, fences left out.
fn prose_lines(text: &str) -> Vec<(usize, &str)> {
    let mut is_fenced = false;
    let mut found = Vec::new();
    for (at, line) in text.lines().enumerate() {
        if line.starts_with("```") {
            is_fenced = !is_fenced;
        } else if !is_fenced {
            found.push((at + 1, line));
        }
    }
    found
}

/// A path with each `{name}` turned into the value mark.
fn with_marked_values(path: &str) -> String {
    let (mut marked, mut is_inside) = (String::new(), false);
    for character in path.chars() {
        match character {
            '{' => {
                is_inside = true;
                marked.push_str(ANY_VALUE);
            }
            '}' => is_inside = false,
            _ if !is_inside => marked.push(character),
            _ => {}
        }
    }
    marked
}

/// `METHOD /path` if a span of code reads so.
fn route_of(span: &str) -> Option<String> {
    let (method, path) = span.split_once(' ')?;
    let path = path.split('?').next()?;
    (METHODS.contains(&method) && path.starts_with('/')).then(|| format!("{method} {}", with_marked_values(path)))
}

/// The code spans that name a route, with lines.
fn named_routes(text: &str) -> Vec<(usize, String)> {
    let spans = |(number, line): (usize, &str)| {
        let inside: Vec<&str> = line.split('`').skip(1).step_by(2).collect();
        inside.into_iter().filter_map(route_of).map(|route| (number, route)).collect::<Vec<_>>()
    };
    prose_lines(text).into_iter().flat_map(spans).collect()
}

/// The cells of a table row.
fn cells(line: &str) -> Vec<&str> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(str::trim).collect()
}

/// A cell that is one code span, unmarked.
fn code_cell(cell: &str) -> Option<&str> {
    let inside = cell.strip_prefix('`')?.strip_suffix('`')?;
    (!inside.contains('`')).then_some(inside)
}

/// The routes that open a row of a table.
fn tabled_routes(text: &str) -> BTreeSet<String> {
    let rows = prose_lines(text).into_iter().filter(|(_, line)| line.starts_with("| `"));
    rows.filter_map(|(_, row)| code_cell(cells(row)[0]).and_then(route_of)).collect()
}

#[test]
fn the_guide_names_every_kept_file_and_folder() {
    let row = GUIDE.lines().find_map(|line| line.strip_prefix(KEPT_ROW)).expect("the row of kept files");
    let (files, rest) = row.split_once(')').expect("its list in brackets");
    let named: BTreeSet<String> =
        files.split(", ").map(|name| format!("{}/{}", dirs::APP, name.trim_matches('`'))).collect();
    assert_eq!(named, KEPT_FILES.map(String::from).into());
    for folder in [dirs::STORES, dirs::UPDATE] {
        assert!(rest.contains(&format!("`{}`", paths::name(folder))), "{folder}");
    }
}

#[test]
fn the_guide_names_every_registered_route_and_no_other() {
    let registered = registered_routes();
    let missing: Vec<String> = registered.difference(&tabled_routes(GUIDE)).map(|route| format!("  {route}")).collect();
    let extra: Vec<String> = named_routes(GUIDE)
        .into_iter()
        .filter(|(_, route)| !registered.contains(route))
        .map(|(line, route)| format!("  {route} (API.md line {line})"))
        .collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "API.md and the route table disagree.\nRoutes missing from a table of API.md:\n{}\nRoutes API.md names that are not registered:\n{}",
        missing.join("\n"),
        extra.join("\n")
    );
}

/// The errors list's codes with their statuses.
fn listed_codes(text: &str) -> BTreeMap<&str, &str> {
    let mut found = BTreeMap::new();
    for (line, row) in prose_lines(text).into_iter().filter(|(_, row)| row.starts_with("| `")) {
        let columns = cells(row);
        let code = code_cell(columns[0]).filter(|code| code.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_'));
        let status = columns.get(1).filter(|status| status.len() == 3 && status.chars().all(|ch| ch.is_ascii_digit()));
        if let (Some(code), Some(status)) = (code, status) {
            assert!(found.insert(code, *status).is_none(), "API.md lists `{code}` twice (line {line})");
        }
    }
    found
}

#[test]
fn the_guide_lists_every_failure_code_with_its_status() {
    let known: BTreeMap<&str, &str> = FAILURES
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut cells = line.split('\t');
            Some((cells.next()?, cells.next()?))
        })
        .collect();
    let listed = listed_codes(GUIDE);
    let faults: Vec<String> = known
        .iter()
        .filter_map(|(code, status)| match listed.get(code) {
            None => Some(format!("  `{code}` ({status}) is missing from the errors list")),
            Some(shown) if shown != status => {
                Some(format!("  `{code}` is {status} in failures.tsv and {shown} in API.md"))
            }
            Some(_) => None,
        })
        .chain(
            listed
                .keys()
                .filter(|code| !known.contains_key(*code))
                .map(|code| format!("  `{code}` is not in failures.tsv")),
        )
        .collect();
    assert!(faults.is_empty(), "API.md's errors list and failures.tsv disagree:\n{}", faults.join("\n"));
}
