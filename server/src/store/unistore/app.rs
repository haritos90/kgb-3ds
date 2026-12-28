//! One app's entry, as the Store shows and runs it.

use std::io;

use super::App;
use super::facts::Facts;
use super::values::{Value, Values, not_a_store};
use crate::failure::Failure;
use crate::json::read::Bytes;
use crate::store::details::{MOST_FILE_BYTES, MOST_SCRIPTS, Script};
use crate::store::note::Origin;
use crate::store::script::{Plan, Step};
use crate::store::words::{MOST_NAME_BYTES, named};

/// The most fields of one step; every kind knows fewer.
const MOST_FIELDS: usize = 8;
/// The most parts of patterns one app keeps while open.
const MOST_PATTERN_PARTS: usize = 4096;
/// A nested value, as a step's checks see it.
const NESTED: &str = "[]";

impl App {
    /// Reads the one entry `source` holds, of the store `from`.
    #[optimize(size)]
    pub(in crate::store) fn read(source: &mut dyn Bytes, from: &Origin) -> io::Result<App> {
        let mut values = Values::new(source, MOST_FILE_BYTES);
        if !values.enters_object()? {
            return Err(not_a_store("byte 0"));
        }
        let (mut app, mut has_facts) = (App::default(), None);
        let mut scripts: Vec<Script> = Vec::new();
        let mut parts = 0;
        while let Some(key) = values.key()? {
            let is_whole = key.len() <= MOST_NAME_BYTES;
            let name = named(&key);
            let is_taken = scripts.iter().any(|script| script.name == name);
            match key.as_str() {
                "info" if has_facts.is_none() => has_facts = Some(app.take(&mut values)?),
                "info" => values.skip()?,
                _ if is_whole && !name.is_empty() && !is_taken && scripts.len() < MOST_SCRIPTS => {
                    scripts.extend(script(&mut values, name, from, &mut parts)?);
                }
                _ => values.skip()?,
            }
        }
        values.next()?;
        app.details.scripts = scripts;
        if has_facts == Some(true) { Ok(app) } else { Err(not_a_store("info")) }
    }

    /// Takes the next value's facts; false when it has none.
    fn take(&mut self, values: &mut Values<'_>) -> io::Result<bool> {
        let Some(Facts { release, details, .. }) = Facts::read(values)? else { return Ok(false) };
        *self = App { release, details };
        Ok(true)
    }
}

/// Refuses `script` when its patterns pass the app's `parts`.
fn keep(script: &mut Script, parts: &mut usize) {
    let Ok(plan) = &script.plan else { return };
    let of = |step: &Step| match step {
        Step::Release { file: pattern, .. } | Step::Extract { members: pattern, .. } => pattern.parts(),
        _ => 0,
    };
    let sum = *parts + plan.steps.iter().map(of).sum::<usize>();
    if sum > MOST_PATTERN_PARTS {
        script.plan = Err(Failure::ScriptPattern.into());
    } else {
        *parts = sum;
    }
}

/// The next value as a download; none without steps.
#[optimize(size)]
fn script(values: &mut Values<'_>, name: String, from: &Origin, parts: &mut usize) -> io::Result<Option<Script>> {
    let mut script = Script { name, size: None, build: None, plan: Ok(Plan::default()) };
    let outside = values.depth();
    let has_steps = match values.value()? {
        Value::List => {
            steps(values, &mut script)?;
            true
        }
        Value::Object => fields(values, &mut script)?,
        _ => false,
    };
    values.leave(outside)?;
    script.finish();
    script.plan = script.plan.and_then(|plan| plan.check(from).map(|()| plan));
    keep(&mut script, parts);
    Ok(has_steps.then_some(script))
}

/// A download's own fields, its object open.
#[optimize(size)]
fn fields(values: &mut Values<'_>, script: &mut Script) -> io::Result<bool> {
    let inside = values.depth();
    let mut has_steps = false;
    while let Some(key) = values.key()? {
        match key.as_str() {
            "script" if !has_steps => {
                has_steps = matches!(values.value()?, Value::List);
                if has_steps {
                    steps(values, script)?;
                }
            }
            "size" if script.size.is_none() => script.size = field(values)?,
            "type" if script.build.is_none() => script.build = field(values)?,
            _ => values.skip()?,
        }
        values.leave(inside)?;
    }
    Ok(has_steps)
}

/// The next value as a download's size or build.
fn field(values: &mut Values<'_>) -> io::Result<Option<String>> {
    Ok(values.whole_text(MOST_NAME_BYTES)?.map(|text| named(&text)))
}

/// Adds the open list's steps, checked as signed ones are.
#[optimize(size)]
fn steps(values: &mut Values<'_>, script: &mut Script) -> io::Result<()> {
    let inside = values.depth();
    loop {
        match values.value()? {
            Value::End => return Ok(()),
            Value::Object => script.add(&step(values)?),
            // No step at all: its kind is unknown.
            other => script.add(&[scalar(other)]),
        }
        values.leave(inside)?;
    }
}

/// A step's kind, fields and values; nothing of too many.
#[optimize(size)]
fn step(values: &mut Values<'_>) -> io::Result<Vec<String>> {
    let inside = values.depth();
    let (mut kind, mut cells) = (None, vec![String::new()]);
    while let Some(key) = values.key()? {
        let value = scalar(values.value()?);
        values.leave(inside)?;
        if key == "type" {
            kind.get_or_insert(value);
        } else if cells.len() > 2 * MOST_FIELDS {
            return Ok(Vec::new());
        } else {
            cells.extend([key, value]);
        }
    }
    cells[0] = kind.unwrap_or_default();
    Ok(cells)
}

/// A step's value as the signed table's files write it.
fn scalar(value: Value) -> String {
    match value {
        Value::Text { text, .. } | Value::Number(text) => text,
        Value::Bool(is_set) => is_set.to_string(),
        Value::Object | Value::List => NESTED.into(),
        Value::Null | Value::End => String::new(),
    }
}
