//! Properties of one item or of several.

use server::files::Weight;
use server::games::Facts;
use server::lock::LockExt;
use server::platform::{Entry, Title};
use ui::Label;
use ui::model::{Bottom, Fact, FileKind, Properties, Tone};

use super::looks::{Found, Item};
use super::manager::Measured;
use super::panel::{archive_facts, fact, package_facts, pixels, stamp};
use super::{Frame, Origin, State, kinds, work};
use crate::app::App;
use crate::language;

/// The most facts `Properties` holds.
const MAX_FACTS: usize = 6;
/// Shown while a value is being measured.
const MEASURING: &str = "…";

/// Such as "2 files, 1 folder".
fn contents(files: usize, folders: usize) -> String {
    let files_part = kinds::files(files as u64);
    let folders_part = kinds::folders(folders as u64);
    match (files, folders) {
        (_, 0) => files_part,
        (0, _) => folders_part,
        _ => language::fill(Label::ListPair, &[&files_part, &folders_part]),
    }
}

impl State {
    /// Measures `targets` when folders are among them.
    pub(super) fn measure(&mut self, app: &App, targets: &[Entry], paths: Vec<String>) {
        if !targets.iter().any(|entry| entry.is_folder) {
            return;
        }
        {
            let mut slot = self.manager.measured.locked();
            // Running or done for the same items already.
            if slot.as_ref().is_some_and(|measured| measured.paths == paths) {
                return;
            }
            *slot = Some(Measured { paths: paths.clone(), weight: None });
        }
        if !work::measure(app, paths, self.manager.measured.clone()) {
            *self.manager.measured.locked() = None;
        }
    }

    /// What measuring exactly `paths` found, once done.
    pub(super) fn weight_of(&self, paths: &[String]) -> Option<Weight> {
        let measured = self.manager.measured.locked();
        measured.as_ref().filter(|measured| measured.paths == paths).and_then(|measured| measured.weight)
    }

    /// A measured size, or a muted mark while measuring.
    fn measured_size(&self, paths: &[String]) -> Fact {
        match self.weight_of(paths) {
            Some(weight) => fact(Label::FactSize, language::size(weight.bytes), Tone::Plain),
            None => fact(Label::FactSize, MEASURING, Tone::Muted),
        }
    }

    fn kind_facts(&self, titles: &[Title], table: &Facts, entry: &Entry) -> Vec<Fact> {
        let item = Item::new(&self.dir, entry);
        let found = self.looks.get(&item).map(|look| &look.found);
        match (kinds::of(entry), found) {
            (FileKind::Folder, found) => {
                let count = match found {
                    Some(Found::Folder { items }) => Some(*items),
                    _ => None,
                };
                let contains = count.map(|items| fact(Label::FactContains, kinds::items(items as u64), Tone::Plain));
                contains.into_iter().chain([self.measured_size(&[item.path])]).collect()
            }
            (FileKind::Package, Some(Found::Package(package))) => {
                let found = package_facts(titles, table, package);
                vec![found.title, found.installed]
            }
            (FileKind::Archive, Some(Found::Archive(Ok(inspection)))) => archive_facts(inspection),
            (FileKind::Picture, Some(Found::Picture(Ok(thumb)))) => {
                vec![fact(Label::FactResolution, pixels(thumb.width, thumb.height), Tone::Plain)]
            }
            _ => Vec::new(),
        }
    }

    fn one(&self, frame: &Frame, titles: &[Title], entry: &Entry) -> Properties {
        let plain = |label: Label, value: String| fact(label, value, Tone::Plain);
        let location = plain(Label::FactLocation, self.dir.clone());
        let size = (!entry.is_folder).then(|| plain(Label::FactSize, language::size(entry.size)));
        let modified =
            self.mtime_of(entry).map(|mtime| plain(Label::FactModified, stamp(frame, mtime, Label::TimeMoment)));
        let general = [Some(location), Some(plain(Label::FilesType, kinds::type_label(entry))), size, modified];
        let table = frame.app.plat.title_facts();
        let kind = self.kind_facts(titles, &table, entry);
        let mut facts: Vec<Fact> = general.into_iter().flatten().chain(kind).collect();
        facts.truncate(MAX_FACTS);
        let position = language::fill(
            Label::PositionOf,
            &[&language::count(self.file.cursor() as u64 + 1), &language::count(self.entries.len() as u64)],
        );
        Properties { kind: kinds::of(entry), name: entry.name.clone(), position, facts }
    }

    fn several(&self, targets: &[&Entry]) -> Properties {
        let folders = targets.iter().filter(|entry| entry.is_folder).count();
        let paths: Vec<String> = targets.iter().map(|entry| self.path_of(&entry.name)).collect();
        let size = if folders == 0 {
            fact(Label::FactSize, language::size(targets.iter().map(|entry| entry.size).sum()), Tone::Plain)
        } else {
            self.measured_size(&paths)
        };
        let facts = vec![
            fact(Label::FactLocation, self.dir.clone(), Tone::Plain),
            fact(Label::FactContains, contents(targets.len() - folders, folders), Tone::Plain),
            size,
        ];
        let name = kinds::items(targets.len() as u64);
        Properties {
            kind: FileKind::Several,
            name,
            position: language::fill(Label::FilesSelected, &[&language::count(targets.len() as u64)]),
            facts,
        }
    }

    pub(super) fn properties_bottom(&self, frame: &Frame, titles: &[Title], from: Origin) -> Bottom {
        let targets = self.targets(from);
        Bottom::Properties(match targets.as_slice() {
            [] => Properties { kind: FileKind::Other, name: String::new(), position: String::new(), facts: Vec::new() },
            [one] => self.one(frame, titles, one),
            many => self.several(many),
        })
    }
}
