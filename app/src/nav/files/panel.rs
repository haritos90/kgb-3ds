//! The list on the top screen, the panel below.

use server::archive::Inspection;
use server::card::dirs;
use server::catalog::Class;
use server::file_type::Action;
use server::games::Facts;
use server::paths;
use server::platform::{Entry, Title};
use server::storage::{self, Storage as Place};
use server::title_id::Kind;
use server::titles::title_type;
use ui::Label;
use ui::model::controls::files;
use ui::model::{Acts, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Focus, Key, Mark, Storage, Tone};
use ui::screens::FILE_LIST_ROWS;

use super::looks::{Found, Item, Look, Package};
use super::{Frame, Page, State, kinds, storages, view};
use crate::language;
use crate::nav::control::Control;
use server::version::Version;

pub fn fact(label: Label, value: impl Into<String>, tone: Tone) -> Fact {
    Fact { label: language::string(label), value: value.into(), tone, mark: None }
}

/// Shown for a version that does not apply.
const NONE: &str = "—";

/// `id`'s version; a dash where 0 stands for none.
pub fn version_text(table: &Facts, (id, product): (u64, &str), version: u16) -> String {
    let is_zero_unset = title_type::class(table, id, product) == Class::Homebrew || Kind::of(id) == Kind::DsiWare;
    match Version::of_app(version) {
        Some(found) => found.to_string(),
        None if is_zero_unset => NONE.to_string(),
        None => Version::of_title(version).to_string(),
    }
}

/// A time in the set formats, joined by `joint`.
pub fn stamp(frame: &Frame, seconds: u64, joint: Label) -> String {
    let (date, clock) = (language::date(seconds, frame.settings.date), language::clock(seconds, frame.settings.time));
    language::fill(joint, &[&date, &clock])
}

pub fn pixels(width: usize, height: usize) -> String {
    format!("{width} × {height}")
}

/// The first fact's label and letter on the card.
pub struct Lead {
    pub label: String,
    pub mark: Option<Mark>,
}

/// What is known of a package and its installed copy.
pub struct PackageFacts {
    pub title: Fact,
    pub lead: Lead,
    /// None for a ticket.
    pub version: Option<Fact>,
    pub installed: Fact,
}

/// Such as "Update · EUR".
fn lead(package: &Package, installed: Option<&Title>) -> Lead {
    let identity = &package.identity;
    let part = |name: Label, letter: Label, tone: Tone| {
        let mark = Mark { letter: language::text(letter).to_string(), tone };
        (language::text(name).to_string(), Some(mark))
    };
    let tone = match (installed, identity.version) {
        (Some(title), Some(version)) if title.version >= version => Tone::Good,
        (Some(_), _) => Tone::Warn,
        (None, _) => Tone::Muted,
    };
    let (name, mark) = match (identity.version, Kind::of(identity.title)) {
        (None, _) => (language::text(Label::FilesTicket).to_string(), None),
        (_, Kind::Game) => part(Label::FilesPartBase, Label::PartGame, tone),
        (_, Kind::Update) => part(Label::FilesPartUpdate, Label::PartUpdate, tone),
        (_, Kind::Dlc) => part(Label::FilesPartDlc, Label::PartDlc, tone),
        (_, Kind::DsiWare) => (language::text(Label::FilesPartDsiware).to_string(), None),
        (_, Kind::Other) => (language::text(Label::FilesPartOther).to_string(), None),
    };
    let label =
        package.region.iter().fold(name, |label, region| language::fill(Label::FilesLeadRegion, &[&label, region]));
    Lead { label, mark }
}

/// Named as installed, else by its icon file or ID.
pub fn package_facts(titles: &[Title], table: &Facts, package: &Package) -> PackageFacts {
    let identity = &package.identity;
    let installed = titles.iter().find(|title| title.id == identity.title);
    let name = installed.map(|title| title.name.clone()).filter(|name| !name.is_empty());
    let name = name.or_else(|| package.name.clone()).unwrap_or_else(|| format!("{:016X}", identity.title));
    let title = fact(Label::FactTitle, name, Tone::Plain);
    let lead = lead(package, installed);
    let installed = match installed {
        Some(title) => {
            let is_current = identity.version.is_none_or(|version| title.version >= version);
            let tone = if is_current { Tone::Good } else { Tone::Warn };
            fact(Label::FactInstalled, version_text(table, (title.id, &title.product), title.version), tone)
        }
        None => fact(Label::FactInstalled, language::text(Label::ValueNotInstalled), Tone::Muted),
    };
    let version = |value| version_text(table, (identity.title, &package.product), value);
    PackageFacts {
        title,
        lead,
        version: identity.version.map(|value| fact(Label::FactVersion, version(value), Tone::Plain)),
        installed,
    }
}

/// The type named by the extension.
fn type_fact(name: &str) -> Fact {
    let value = kinds::named_type(name).map_or_default(|label| language::text(label).to_string());
    fact(Label::FilesType, value, Tone::Plain)
}

/// Contains and Unpacked, when the archive could be read.
pub fn archive_facts(inspection: &Inspection) -> Vec<Fact> {
    let facts = |contents: server::archive::Contents| {
        let files = kinds::files(contents.files);
        vec![
            fact(Label::FactContains, files, Tone::Plain),
            fact(Label::FactUnpacked, language::size(contents.bytes), Tone::Plain),
        ]
    };
    inspection.contents.map_or_default(facts)
}

impl State {
    /// What A says for `entry`; none when A does nothing.
    pub(super) fn primary_label(&self, frame: &Frame, entry: &Entry) -> Option<Label> {
        let action = kinds::action(entry);
        let acts = match action {
            Some(Action::CopyTo) if kinds::is_homebrew(&entry.name) => self.places_homebrew(),
            Some(Action::CopyTo) => self.ds_target(entry).is_some(),
            Some(Action::Install | Action::Convert | Action::Play) => self.installs_here(),
            Some(Action::Extract) => !self.is_read_only(),
            Some(Action::Open) | None => true,
        };
        if !acts {
            return None;
        }
        if action == Some(Action::Play) {
            let path = self.path_of(&entry.name);
            if frame.app.music.live_path().as_deref().is_some_and(|live| paths::is_same(live, &path)) {
                return Some(Label::ControlPlaying);
            }
        }
        kinds::primary(entry)
    }

    /// A and B on the top screen's bottom line.
    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        if self.shows_progress() {
            return vec![Control::named(&[Key::B], Label::ControlCancel)];
        }
        if self.is_stopping() {
            return Vec::new();
        }
        if self.is_watching() {
            return vec![
                Control::named(&[Key::B], Label::ControlBackground),
                Control::named(&[Key::X], Label::ControlCancel),
            ];
        }
        let back = Control::named(&[Key::B], Label::ControlBack);
        let choose = Control::named(&[Key::A], Label::ControlChoose);
        match self.page {
            Page::List => {
                let entry = self.entries.get(self.file.cursor());
                let open = entry
                    .and_then(|entry| self.primary_label(frame, entry))
                    .map(|label| Control::named(&[files::PRIMARY], label));
                let clear = Control::named(&[Key::B], Label::ControlClearSearch);
                let leave = if self.is_searching() { Some(clear) } else { self.can_go_up(frame).then_some(back) };
                let search = Control::chord(&[Key::L, Key::R], Label::ControlSearch);
                open.into_iter().chain(leave).chain([search]).collect()
            }
            Page::Actions { .. } | Page::View { .. } | Page::Convert { .. } | Page::Card { .. } => vec![choose, back],
            Page::Picture => self.picture_controls(back),
            Page::Properties { .. } | Page::Text | Page::Dump => vec![back],
            Page::Edit => self.edit_controls(),
            Page::Storages => {
                self.shelf_opens(frame).then(|| Control::named(&[Key::A], Label::ControlOpen)).into_iter().collect()
            }
        }
    }

    fn look_of(&self, entry: &Entry) -> Option<&Look> {
        self.looks.get(&Item::new(&self.dir, entry))
    }

    /// From the folder's times, else from the item's look.
    pub(super) fn mtime_of(&self, entry: &Entry) -> Option<u64> {
        entry.mtime.or_else(|| self.look_of(entry).and_then(|look| look.mtime))
    }

    fn row(&self, frame: &Frame, entry: &Entry) -> FileEntry {
        let meta = match (self.layout.has_sizes, entry.is_folder) {
            (false, _) => String::new(),
            (true, true) => {
                let path = self.path_of(&entry.name);
                // A kept number stands in until the card answers.
                let kept = || frame.app.dirs.direct_items(&path).or_else(|| self.details.items(entry));
                match self.details.new_items(entry) {
                    Some(items) => kinds::items(items as u64),
                    None if self.details.is_items_unknown(entry) => String::new(),
                    None => kept()
                        .or_else(|| self.looks.items_in(&path))
                        .map_or_else(|| language::PENDING.to_string(), |items| kinds::items(items as u64)),
                }
            }
            (true, false) => language::size(entry.size),
        };
        let date = match (self.layout.has_dates, self.mtime_of(entry)) {
            (true, Some(mtime)) => stamp(frame, mtime, Label::TimeMomentTight),
            (true, None) if self.details.is_unknown(entry) => language::UNKNOWN.to_string(),
            (true, None) => language::PENDING.to_string(),
            (false, _) => String::new(),
        };
        let is_marked = self.manager.marked.contains(&entry.name);
        FileEntry { kind: kinds::of(entry), name: entry.name.clone(), meta, date, is_marked }
    }

    /// Such as "2 selected · 3.3 MB"; folders need measuring.
    fn selected(&self) -> String {
        let marked = || self.entries.iter().filter(|entry| self.manager.marked.contains(&entry.name));
        let files = marked().all(|entry| !entry.is_folder).then(|| marked().map(|entry| entry.size).sum());
        let measured = || {
            let paths: Vec<String> = marked().map(|entry| self.path_of(&entry.name)).collect();
            self.weight_of(&paths).map(|weight| weight.bytes)
        };
        let bytes = files.or_else(measured);
        let count = language::count(marked().count() as u64);
        match bytes {
            Some(bytes) => language::fill(Label::FilesSelectedSize, &[&count, &language::size(bytes)]),
            None => language::fill(Label::FilesSelected, &[&count]),
        }
    }

    #[optimize(speed)]
    pub(super) fn list(&self, frame: &Frame) -> FileList {
        let found = storage::locate(&self.dir);
        let (place, within) = found.map_or((Place::Sd, "/"), |found| (found.storage, found.within));
        let mut crumbs = vec![storages::name(place).to_string()];
        crumbs.extend(within.split('/').filter(|part| !part.is_empty()).map(String::from));
        let is_marked = |entry: &Entry| self.manager.marked.contains(&entry.name);
        let has_marks = !self.manager.marked.is_empty() && self.entries.iter().any(is_marked);
        let (summary, summary_tone) = if has_marks {
            (self.selected(), Tone::Accent)
        } else {
            let items = kinds::items(self.entries.len() as u64);
            (language::fill(Label::FilesSummary, &[&items, &view::label(self.layout)]), Tone::Muted)
        };
        let rows = self.file.list(self.entries.len(), FILE_LIST_ROWS, |i| self.row(frame, &self.entries[i]));
        let storage = self.room(frame, place).map(|space| Storage { free: space.free, total: space.total });
        FileList {
            crumbs,
            summary,
            summary_tone,
            is_busy: self.is_enriching_details(frame.app),
            storage,
            focus: self.focus(),
            search: self.search.text().to_string(),
            has_ticks: !self.is_choosing,
            rows,
        }
    }

    /// What the open page acts on.
    pub(super) fn focus(&self) -> Focus {
        match self.page {
            Page::Actions { .. } | Page::Properties { .. } | Page::Convert { .. } | Page::Card { .. } => Focus::Item,
            Page::View { .. } => Focus::List,
            Page::List | Page::Picture | Page::Text | Page::Dump | Page::Edit | Page::Storages => Focus::None,
        }
    }

    /// A package older than its installed title, as a line.
    pub(super) fn older_than_installed(&self, titles: &[Title], entry: &Entry) -> Option<String> {
        let Some(Look { found: Found::Package(package), .. }) = self.look_of(entry) else { return None };
        let version = package.identity.version?;
        let installed = titles.iter().find(|title| title.id == package.identity.title)?;
        let [current, older] = [installed.version, version].map(|value| Version::of_title(value).to_string());
        (installed.version > version).then(|| language::fill(Label::PromptOlder, &[&current, &older]))
    }

    /// Up to three facts for the panel, by kind.
    fn facts(&self, titles: &[Title], table: &Facts, entry: &Entry) -> Vec<Fact> {
        if let Some(folder) = self.ds_target(entry) {
            return vec![fact(Label::FactGoesTo, folder, Tone::Plain)];
        }
        let found = self.look_of(entry).map(|look| &look.found);
        match (kinds::of(entry), found) {
            (FileKind::Package, _) if kinds::is_homebrew(&entry.name) && self.places_homebrew() => {
                vec![fact(Label::FactGoesTo, dirs::HOMEBREW, Tone::Plain)]
            }
            (FileKind::Package, _) if kinds::is_homebrew(&entry.name) => {
                vec![fact(Label::FilesType, kinds::type_label(entry), Tone::Plain)]
            }
            (FileKind::Package, Some(Found::Package(package))) => {
                let found = package_facts(titles, table, package);
                let title = Fact { label: found.lead.label, mark: found.lead.mark, ..found.title };
                [Some(title), found.version, Some(found.installed)].into_iter().flatten().collect()
            }
            (FileKind::Package, _) if kinds::needs_conversion(&entry.name) => vec![type_fact(&entry.name)],
            (FileKind::Other, _) if kinds::named_type(&entry.name).is_some() => vec![type_fact(&entry.name)],
            (FileKind::Text | FileKind::Audio, _) => {
                vec![fact(Label::FilesType, kinds::type_label(entry), Tone::Plain)]
            }
            (FileKind::Archive, Some(Found::Archive(Ok(inspection)))) => archive_facts(inspection),
            (FileKind::Picture, found) => {
                let size = match found {
                    Some(Found::Picture(Ok(thumb))) => {
                        Some(fact(Label::FactResolution, pixels(thumb.width, thumb.height), Tone::Plain))
                    }
                    _ => None,
                };
                size.into_iter().chain([fact(Label::FilesType, kinds::format(&entry.name), Tone::Plain)]).collect()
            }
            (FileKind::Folder, Some(Found::Folder { items })) => {
                vec![fact(Label::FactContains, kinds::items(*items as u64), Tone::Plain)]
            }
            _ => Vec::new(),
        }
    }

    fn info(&self, frame: &Frame, titles: &[Title], entry: &Entry) -> FileInfo {
        let kind = kinds::of(entry);
        let what = match kind {
            FileKind::Folder => language::string(Label::TypeFolder),
            FileKind::Archive => {
                language::fill(Label::FilesSummary, &[kinds::format(&entry.name), &language::size(entry.size)])
            }
            _ => language::size(entry.size),
        };
        let detail = match self.mtime_of(entry) {
            Some(mtime) => language::fill(Label::FilesSummary, &[&what, &stamp(frame, mtime, Label::TimeMoment)]),
            None => what,
        };
        let preview = match self.look_of(entry).map(|look| &look.found) {
            Some(Found::Picture(Ok(thumb))) => Some(thumb.preview.clone()),
            _ => None,
        };
        FileInfo {
            kind,
            name: entry.name.clone(),
            position: language::fill(
                Label::PositionOf,
                &[&language::count(self.file.cursor() as u64 + 1), &language::count(self.entries.len() as u64)],
            ),
            detail,
            facts: self.facts(titles, &frame.app.plat.title_facts(), entry),
            preview,
        }
    }

    /// Such as "FBI.cia · Copy"; empty without a clipboard.
    pub(super) fn clipboard_text(&self) -> String {
        let clip = |clip: &super::manager::Clipboard| {
            language::fill(
                if clip.is_moving { Label::FilesClipboardMove } else { Label::FilesClipboardCopy },
                &[&clip.label()],
            )
        };
        self.manager.clipboard.as_ref().map_or_default(clip)
    }

    #[optimize(speed)]
    pub(super) fn panel(&self, frame: &Frame, titles: &[Title]) -> FilePanel {
        let entry = self.entries.get(self.file.cursor());
        let on_nand = storage::is_on_nand(&self.dir);
        let status = match self.manager.marked.len() {
            _ if on_nand => language::text(Label::NandEnabled).to_string(),
            0 if self.is_read_only() => language::text(Label::FilesReadOnly).to_string(),
            0 => String::new(),
            marked => language::fill(Label::FilesSelected, &[&language::count(marked as u64)]),
        };
        let status_tone = if on_nand { Tone::Bad } else { Tone::Muted };
        FilePanel {
            is_searched: self.is_searching(),
            item: entry.map(|entry| self.info(frame, titles, entry)),
            can_go_up: self.can_go_up(frame),
            primary: entry.and_then(|entry| self.primary_label(frame, entry)).map(language::string),
            status,
            is_primary_on: true,
            status_tone,
            mini_player: None,
            acts: Acts::All,
            clipboard: self.clipboard_text(),
            empty: ui::model::PanelEmpty::Folder,
        }
    }
}
