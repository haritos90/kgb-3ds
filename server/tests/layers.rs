//! Layers: modules import their own layer and below, never cyclically.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use std::collections::{BTreeMap, BTreeSet};

use source::{Source, sources};

/// The layers from the bottom, and the modules each holds.
const LAYERS: [(&str, &[&str]); 7] = [
    (
        "base",
        &[
            "battery",
            "bytes",
            "failure",
            "json",
            "lock",
            "message::level",
            "paths",
            "period",
            "store::words",
            "time",
            "toast",
            "version",
        ],
    ),
    ("platform", &["card", "net::waits", "platform"]),
    (
        "formats",
        &[
            "banner",
            "cci::certs",
            "cci::package",
            "cci::source",
            "cia",
            "dump",
            "file_type",
            "firm::search",
            "mirror",
            "ncch",
            "region",
            "retroarch::system",
            "roms::header",
            "signature",
            "smdh",
            "title_id",
            "titles::ticket_db",
            "titles::tickets",
            "wrap",
            "x509",
        ],
    ),
    ("state", &["config", "message", "state", "storage", "views"]),
    (
        "domain",
        &[
            "archive",
            "browse",
            "catalog",
            "cci",
            "changes",
            "clock",
            "diag",
            "ds",
            "emu",
            "files",
            "firm",
            "games",
            "homebrew",
            "install",
            "loader",
            "music",
            "net::anchors",
            "net::dns",
            "net::udp",
            "pump",
            "retroarch",
            "roms",
            "saves",
            "screenshot",
            "sources",
            "storage::joined",
            "storage::saves",
            "storage::served",
            "store",
            "text",
            "titles",
            "titles::taken",
            "undo",
            "wifi",
            "wrap::sync",
        ],
    ),
    (
        "transport",
        &[
            "api",
            "auth",
            "ctx",
            "dav",
            "homebrew::response",
            "http",
            "install::http",
            "mdns",
            "net",
            "net::stopping",
            "origin",
            "router",
            "routes",
            "upload",
            "vfs",
            "web",
        ],
    ),
    ("stand-in", &["host"]),
];

/// Most imports from a layer above the importer's.
const UPWARD_IMPORTS: usize = 1;
/// Modules that import themselves round a cycle, at most.
const CYCLE_MODULES: usize = 7;

const SOURCE_ROOT: &str = "server/src/";

fn is_ident(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// A file's module by segments; none for the root.
fn module_of(path: &str) -> Option<Vec<String>> {
    let inner = path.strip_prefix(SOURCE_ROOT)?.strip_suffix(".rs")?;
    let inner = inner.strip_suffix("/mod").unwrap_or(inner);
    (inner != "lib").then(|| inner.split('/').map(String::from).collect())
}

fn entries() -> impl Iterator<Item = &'static str> {
    LAYERS.iter().flat_map(|(_, modules)| modules.iter().copied())
}

/// The longest entry naming `module` or a parent.
fn entry_of(module: &[String]) -> Option<&'static str> {
    let holds = |entry: &&str| {
        let parts: Vec<&str> = entry.split("::").collect();
        module.len() >= parts.len() && parts.iter().zip(module).all(|(part, segment)| part == segment)
    };
    entries().filter(holds).max_by_key(|entry| entry.split("::").count())
}

fn layer_of(entry: &str) -> usize {
    LAYERS.iter().position(|(_, modules)| modules.contains(&entry)).unwrap()
}

/// `rest` past an `as` rename.
fn past_alias(rest: &str) -> &str {
    let trimmed = rest.trim_start();
    trimmed.strip_prefix("as ").map_or(rest, |alias| alias.trim_start().trim_start_matches(is_ident))
}

/// Reads one use tree into `paths`; returns what follows.
fn walk<'a>(rest: &'a str, prefix: &[String], paths: &mut Vec<Vec<String>>) -> &'a str {
    let mut path = prefix.to_vec();
    let mut rest = rest.trim_start();
    loop {
        if let Some(group) = rest.strip_prefix('{') {
            rest = group.trim_start();
            while !rest.starts_with('}') && !rest.is_empty() {
                let after = walk(rest, &path, paths).trim_start();
                let after = after.strip_prefix(',').unwrap_or(after).trim_start();
                if after.len() == rest.len() {
                    break;
                }
                rest = after;
            }
            return rest.strip_prefix('}').unwrap_or(rest);
        }
        let name: String = rest.chars().take_while(|character| is_ident(*character) || *character == '*').collect();
        if name.is_empty() {
            paths.push(path);
            return rest;
        }
        rest = &rest[name.len()..];
        if name != "self" && name != "*" {
            path.push(name);
        }
        let Some(next) = rest.strip_prefix("::") else {
            paths.push(path);
            return past_alias(rest);
        };
        rest = next.trim_start();
    }
}

/// The module a line declares as `mod name;`.
fn declared(line: &str) -> Option<&str> {
    let name = line.trim().strip_suffix(';')?.rsplit_once("mod ")?.1;
    name.chars().all(is_ident).then_some(name)
}

/// The modules a file declares.
fn children(text: &str) -> Vec<&str> {
    text.lines().filter_map(declared).collect()
}

/// Modules compiled only for tests, declared after `#[cfg(test)]`.
fn test_modules(sources: &[Source]) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for source in sources {
        let Some(module) = module_of(&source.path) else { continue };
        let lines: Vec<&str> = source.text.lines().collect();
        for pair in lines.windows(2).filter(|pair| pair[0].trim() == "#[cfg(test)]") {
            found.extend(children(pair[1]).into_iter().map(|name| [module.clone(), vec![name.to_string()]].concat()));
        }
    }
    found
}

/// Every module path `text` names, from the crate root.
fn imports(text: &str, module: &[String]) -> Vec<Vec<String>> {
    let starts_path = |at: usize| {
        !text[..at].ends_with(|character: char| is_ident(character) || character == ':' || character == '$')
    };
    let mut found = Vec::new();
    let mut read = |anchor: &str, base: Vec<String>, keeps: bool| {
        for (at, _) in text.match_indices(anchor).filter(|(at, _)| starts_path(*at)) {
            let from = if keeps { at } else { at + anchor.len() };
            let mut paths = Vec::new();
            walk(&text[from..], &[], &mut paths);
            for path in paths {
                let mut base = base.clone();
                let ups = path.iter().take_while(|segment| *segment == "super").count();
                base.truncate(base.len().saturating_sub(ups));
                found.push([base, path[ups..].to_vec()].concat());
            }
        }
    };
    read("crate::", Vec::new(), false);
    read("super::", module[..module.len() - 1].to_vec(), false);
    read("self::", module.to_vec(), false);
    for child in children(text) {
        read(&format!("{child}::"), module.to_vec(), true);
    }
    found
}

struct Graph {
    /// Each file's imports from a layer above its own.
    upward: Vec<String>,
    edges: BTreeMap<&'static str, BTreeSet<&'static str>>,
    unplaced: Vec<String>,
}

fn graph() -> Graph {
    let sources = sources();
    let tests = test_modules(&sources);
    let is_test_module = |module: &Vec<String>| tests.iter().any(|test| module.starts_with(test));
    let mut graph = Graph { upward: Vec::new(), edges: BTreeMap::new(), unplaced: Vec::new() };
    let shipped = sources.iter().filter(|source| source.crate_name() == "server" && !source.is_test());
    for source in shipped {
        let Some(module) = module_of(&source.path).filter(|module| !is_test_module(module)) else { continue };
        let Some(entry) = entry_of(&module) else {
            graph.unplaced.push(source.path.clone());
            continue;
        };
        let code: Vec<&str> = source.shipped().lines().filter(|line| !line.trim_start().starts_with("//")).collect();
        let targets: BTreeSet<&str> = imports(&code.join("\n"), &module)
            .iter()
            .filter_map(|path| entry_of(path))
            .filter(|target| *target != entry)
            .collect();
        for target in &targets {
            if layer_of(target) > layer_of(entry) {
                let (from, to) = (LAYERS[layer_of(entry)].0, LAYERS[layer_of(target)].0);
                graph.upward.push(format!("{} ({from}) imports {target} ({to})", source.path));
            }
        }
        graph.edges.entry(entry).or_default().extend(targets);
    }
    graph
}

/// Every entry `from` reaches through one import or more.
fn reach(edges: &BTreeMap<&'static str, BTreeSet<&'static str>>, from: &str) -> BTreeSet<&'static str> {
    let mut seen = BTreeSet::new();
    let mut next: Vec<&str> = edges.get(from).into_iter().flatten().copied().collect();
    while let Some(entry) = next.pop() {
        if seen.insert(entry) {
            next.extend(edges.get(entry).into_iter().flatten().copied());
        }
    }
    seen
}

/// The groups of entries that reach each other.
fn cycles(edges: &BTreeMap<&'static str, BTreeSet<&'static str>>) -> Vec<Vec<&'static str>> {
    let reached: BTreeMap<&str, BTreeSet<&str>> = entries().map(|entry| (entry, reach(edges, entry))).collect();
    let mut groups: Vec<Vec<&str>> = Vec::new();
    for entry in entries().filter(|entry| reached[entry].contains(entry)) {
        if !groups.iter().flatten().any(|grouped| *grouped == entry) {
            let mutual = |other: &&&str| reached[**other].contains(entry);
            groups.push(reached[entry].iter().filter(mutual).copied().collect());
        }
    }
    groups
}

#[test]
fn use_trees_name_every_path() {
    let mut paths = Vec::new();
    let rest = walk("{a::{self, B as C}, d::*, e}; rest", &["x".to_string()], &mut paths);
    assert_eq!(rest, "; rest");
    let joined: Vec<String> = paths.iter().map(|path| path.join("::")).collect();
    assert_eq!(joined, ["x::a", "x::a::B", "x::d", "x::e"]);
    let module = ["install".to_string(), "http".to_string()];
    let text = "use super::slot::Slot;\nuse crate::{http::Reply, json};\nmod part;\nlet x = part::open();\n$crate::no";
    let found: Vec<String> = imports(text, &module).iter().map(|path| path.join("::")).collect();
    assert_eq!(found, ["http::Reply", "json", "install::slot::Slot", "install::http::part::open"]);
}

#[test]
fn every_module_has_one_layer() {
    let graph = graph();
    assert!(graph.unplaced.is_empty(), "files in no layer: {:#?}", graph.unplaced);
    let all: Vec<&str> = entries().collect();
    let once: BTreeSet<&str> = all.iter().copied().collect();
    assert_eq!(all.len(), once.len(), "a module in two layers");
    let sources = sources();
    let modules: Vec<Vec<String>> = sources.iter().filter_map(|source| module_of(&source.path)).collect();
    let stale: Vec<&str> =
        entries().filter(|entry| !modules.iter().any(|module| entry_of(module) == Some(*entry))).collect();
    assert!(stale.is_empty(), "layers name modules that are gone: {stale:?}");
}

#[test]
fn modules_import_downward_and_round_no_cycle() {
    let graph = graph();
    let found = graph.upward.len();
    assert!(found <= UPWARD_IMPORTS, "{found} upward imports, the ceiling is {UPWARD_IMPORTS}: {:#?}", graph.upward);
    assert_eq!(found, UPWARD_IMPORTS, "{found} upward imports: lower UPWARD_IMPORTS to {found}");
    let cycles = cycles(&graph.edges);
    let found = cycles.iter().map(Vec::len).sum::<usize>();
    let listed: Vec<String> = cycles.iter().map(|group| group.join(" ")).collect();
    assert!(found <= CYCLE_MODULES, "{found} modules in a cycle, the ceiling is {CYCLE_MODULES}: {listed:#?}");
    assert_eq!(found, CYCLE_MODULES, "{found} modules in a cycle: lower CYCLE_MODULES to {found}");
}
