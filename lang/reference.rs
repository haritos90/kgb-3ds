//! Names of other rows in a text, such as `{tab_home}`.

use std::collections::HashMap;

use super::{FORM_MARK, Row, insides};
use crate::tsv;

/// Where each row's key stands in the table.
type Places<'a> = HashMap<&'a str, usize>;

/// Keys, and names with an underscore, are references.
fn is_reference(name: &str, places: &Places) -> bool {
    places.contains_key(name) || (name.contains('_') && tsv::is_key(name))
}

/// The names of the references in `text`, in order.
fn named<'a>(text: &'a str, places: &Places) -> Vec<&'a str> {
    insides(text).unwrap_or_default().into_iter().filter(|inside| is_reference(inside, places)).collect()
}

/// `text` with each gap that `change` answers replaced.
fn rewritten<'a>(text: &str, change: impl Fn(&str) -> Option<&'a str>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((inside, tail)) = after.split_once('}') else { break };
        out.push_str(before);
        match change(inside) {
            Some(replacement) => out.push_str(replacement),
            None => out.extend(["{", inside, "}"]),
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// Names as a translator reads them.
fn listed(names: &[&str]) -> String {
    if names.is_empty() {
        return "no name".into();
    }
    names.iter().map(|name| format!("`{{{name}}}`")).collect::<Vec<_>>().join(", ")
}

/// What is wrong with the names `row`'s default text uses.
fn faults(row: &Row, rows: &[Row], places: &Places) -> Vec<String> {
    let fault = |name: &str| {
        let Some(target) = places.get(name).map(|at| &rows[*at]) else {
            return Some(format!("`{}` names `{{{name}}}`, but no row has the key `{name}`", row.key));
        };
        let text = target.first();
        if let Some(next) = named(text, places).first() {
            return Some(format!(
                "`{}` names `{{{name}}}`, which names `{{{next}}}` in turn; a name may stand for plain text only",
                row.key
            ));
        }
        text.contains(['{', FORM_MARK]).then(|| {
            let key = &row.key;
            format!("`{key}` names `{{{name}}}`, whose text has a gap or a form; a name may stand for plain text only")
        })
    };
    named(row.first(), places).into_iter().filter_map(fault).map(|fault| format!("{}: {fault}", row.at)).collect()
}

/// The names in `text`, in alphabetical order.
fn sorted<'a>(text: &'a str, places: &Places) -> Vec<&'a str> {
    let mut names = named(text, places);
    names.sort_unstable();
    names
}

/// Languages that name other rows than the default text does.
fn mismatches(row: &Row, codes: &[String], places: &Places) -> Vec<String> {
    let wanted = sorted(row.first(), places);
    let differs = |(code, text): (&String, &String)| {
        let found = sorted(text, places);
        (!text.is_empty() && found != wanted).then(|| {
            let (key, default) = (&row.key, &codes[0]);
            let (wanted, found) = (listed(&wanted), listed(&found));
            format!(
                "{}: `{key}` names {wanted} in `{default}` but {found} in `{code}`; keep the default's names",
                row.at
            )
        })
    };
    codes.iter().zip(&row.texts).skip(1).filter_map(differs).collect()
}

/// Fills each name from its row; returns the faults found.
pub(super) fn fill(rows: &mut [Row], codes: &[String]) -> Vec<String> {
    let keys: Vec<String> = rows.iter().map(|row| row.key.clone()).collect();
    let places: Places = keys.iter().enumerate().map(|(at, key)| (key.as_str(), at)).collect();
    let found = rows
        .iter()
        .flat_map(|row| faults(row, rows, &places).into_iter().chain(mismatches(row, codes, &places)))
        .collect();
    let written: Vec<Vec<String>> = rows.iter().map(|row| row.texts.clone()).collect();
    for row in rows.iter_mut() {
        for (language, text) in row.texts.iter_mut().enumerate() {
            let stands = |name: &str| {
                let target = &written[*places.get(name)?];
                Some(if target[language].is_empty() { target[0].as_str() } else { target[language].as_str() })
            };
            *text = rewritten(text, stands);
        }
    }
    found
}
