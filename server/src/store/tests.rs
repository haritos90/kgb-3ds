//! Scripts through made-up sites, on a stand-in card and console.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use super::fetch::Web;
use super::follow::{Ask, Listed, Look, Phase, Question};
use super::note::{Installed, Noted, Origin, Placed};
use super::script::{Plan, Step};
use super::*;
use crate::archive::members::Load;
use crate::config::{Settings, UndoSpace};
use crate::failure::{Failure, Fault};
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::host::{HostFs, HostSystem, Site};
use crate::install::test_cia;
use crate::platform::{Space, Titles};
use crate::state::{Job, Kind, Subject};
use crate::tests::waiting::wait_until;
use crate::undo::{self, Seen};

pub(super) mod card;
mod notes;
mod removals;
mod rows;
mod turns;

pub(super) const SITE: &str = "https://example.com";
pub(super) const TITLE: u64 = 0x0004_0000_0009_9900;

/// A step's kind, and its fields and values in turn.
pub(super) type Line<'a> = (&'a str, &'a [&'a str]);

pub(super) struct Rig {
    pub root: PathBuf,
    pub system: Arc<HostSystem>,
    pub state: Arc<State>,
    pub fs: Arc<dyn Fs>,
    pub installer: Arc<Installer>,
    pub store: Store,
}

pub(super) fn rig(test: &str) -> Rig {
    rig_with(test, HostSystem::default(), None, Box::new(|_| None))
}

/// A rig whose card acts at chosen moments.
pub(super) fn rig_at(test: &str, at: Moment) -> Rig {
    rig_with(test, HostSystem::default(), None, at)
}

pub(super) fn rig_with(test: &str, system: HostSystem, space: Option<Space>, at: Moment) -> Rig {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit").join(test);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let state = State::new(Settings::default());
    let inner = HostFs::new(&root).unwrap();
    let inner = match space {
        Some(space) => inner.with_space(space),
        None => inner,
    };
    let fs: Arc<dyn Fs> = Arc::new(Snag { inner, state: state.clone(), at });
    let system = Arc::new(system);
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    let store = Store::new(installer.clone(), fs.clone(), state.clone(), Arc::default());
    Rig { root, system, state, fs, installer, store }
}

/// The steps `lines` name, checked as a details file's are.
pub(super) fn plan(lines: &[Line<'_>]) -> Plan {
    let step = |(kind, fields): &Line<'_>| {
        let fields: Vec<String> = fields.iter().map(|field| (*field).into()).collect();
        Step::parse(kind, &fields).unwrap()
    };
    Plan { steps: lines.iter().map(step).collect(), ..Plan::default() }
}

pub(super) fn order(app: &str, script: &str, lines: &[Line<'_>]) -> Order {
    let (version, released) = ("v1.0".into(), "2026-05-01".into());
    let (app, script, plan) = (app.into(), script.into(), plan(lines));
    let (named, gone, ids, called, is_step_back) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), false);
    Order {
        origin: Origin::Table,
        app,
        script,
        version,
        released,
        plan,
        named,
        gone,
        agreed: Agreed::default(),
        ids,
        called,
        titles: Vec::new(),
        installed: String::new(),
        is_step_back,
    }
}

/// A package of `TITLE` numbered `version`.
pub(super) fn package(version: u16) -> Vec<u8> {
    let mut bytes = test_cia(TITLE);
    bytes[0x221C..0x221E].copy_from_slice(&version.to_be_bytes());
    bytes
}

/// Gives the undo space `megabytes`; none turns it off.
pub(super) fn size_undo(rig: &Rig, megabytes: u32) {
    let undo_space = UndoSpace::ALL.into_iter().find(|space| space.megabytes() == megabytes).unwrap();
    rig.state.set_settings(Settings { undo_space, ..Settings::default() });
}

/// Waits for `is_done`.
pub(super) fn wait(what: &str, is_done: impl Fn() -> bool) {
    wait_until(is_done, what);
}

/// Every file below `folder` but the app's own.
fn files(root: &Path, folder: &str, found: &mut Vec<String>) {
    let mut entries: Vec<_> =
        std::fs::read_dir(root.join(folder)).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    entries.sort();
    for name in entries {
        let path = format!("{folder}{}", name.to_string_lossy());
        if path == "3ds/kgb" {
            continue;
        }
        if root.join(&path).is_dir() {
            let before = found.len();
            files(root, &format!("{path}/"), found);
            if found.len() == before && path != "3ds" {
                found.push(format!("{path}/"));
            }
        } else {
            let bytes = std::fs::read(root.join(&path)).unwrap();
            let text =
                if bytes.len() > 100 { format!("{} bytes", bytes.len()) } else { String::from_utf8(bytes).unwrap() };
            found.push(format!("{path}={text}"));
        }
    }
}

/// The question `follow` waits with.
pub(super) fn question(follow: &Follow) -> Question {
    wait("a question", || !matches!(follow.look().phase, Phase::Waiting | Phase::Running));
    let asked = if let Phase::Asking(question) = follow.look().phase { Some(question) } else { None };
    asked.unwrap()
}

/// What a question about `paths` lists.
pub(super) fn listed(paths: &[&str]) -> Listed {
    Listed { first: paths.iter().map(|path| (*path).into()).collect(), count: paths.len() }
}

/// Answers `follow`'s next question; returns what it asked.
pub(super) fn answer(follow: &Follow, is_yes: bool) -> Ask {
    let Question { number, ask } = question(follow);
    assert!(follow.answer(number, is_yes));
    Arc::unwrap_or_clone(ask)
}

/// How the file at `path` looks; missing means empty.
pub(super) fn look(fs: &dyn Fs, path: &str) -> Seen {
    fs.stat(path).map_or(Seen { size: 0, mtime: None }, |found| Seen::of(&found))
}

/// Gives the file at `at` a time of its own.
pub(super) fn stamp(at: &Path) {
    static PUT: AtomicU64 = AtomicU64::new(1_900_000_000);
    let time = UNIX_EPOCH + Duration::from_secs(PUT.fetch_add(10, Ordering::Relaxed));
    std::fs::File::options().write(true).open(at).unwrap().set_modified(time).unwrap();
}

impl Rig {
    /// Answers `SITE`'s `path` with `bytes`.
    pub fn serve(&self, path: &str, bytes: &[u8]) {
        let length = Some(bytes.len() as u64);
        self.system.sites.serve(&format!("{SITE}{path}"), Site::Body { bytes: bytes.to_vec(), length });
    }

    /// Puts a person's file.
    pub fn put(&self, path: &str, text: &str) {
        let at = self.root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, text).unwrap();
        stamp(&at);
    }

    /// Puts a file of `size` zeros.
    pub fn put_sized(&self, path: &str, size: u64) {
        self.put(path, "");
        let at = self.root.join(path);
        std::fs::File::options().write(true).open(&at).unwrap().set_len(size).unwrap();
        stamp(&at);
    }

    /// The note's line of the file at `path`.
    pub fn line(&self, path: &str) -> String {
        let Seen { size, mtime } = look(self.fs.as_ref(), path);
        format!("+\t{path}\t{size}/{}\n", mtime.map_or_default(|time| time.to_string()))
    }

    /// Every file of the card, and every empty folder.
    pub fn card(&self) -> Vec<String> {
        let mut found = Vec::new();
        files(&self.root, "", &mut found);
        found
    }

    /// What waits in the install queue's folder.
    pub fn aside(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.root.join("3ds/kgb/queue")).unwrap();
        entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
    }

    pub fn titles(&self) -> Vec<u64> {
        self.system.titles(false).unwrap().iter().map(|title| title.id).collect()
    }

    /// Paths the undo space holds, one list a change.
    pub fn undone(&self) -> Vec<Vec<String>> {
        let entries = undo::entries(self.fs.as_ref(), &self.state).unwrap();
        let paths = |entry: &undo::Entry| entry.items.iter().map(|item| item.path.clone()).collect();
        entries.iter().map(paths).collect()
    }

    /// Queues `order`, whose sheet named all that is there.
    pub fn start(&self, mut order: Order) -> Arc<Follow> {
        let named = std::cell::RefCell::new(Vec::new());
        note::every_file(self.fs.as_ref(), "/", |path| {
            named.borrow_mut().push(path.to_string());
            true
        });
        order.named = named.into_inner();
        order.gone = order.plan.gone(|path| self.root.join(&path[1..]).is_dir());
        order.gone.extend(order.named.iter().cloned());
        self.start_unnamed(order)
    }

    /// Undoes what was done last.
    pub fn undo_last(&self) {
        let entry = undo::entries(self.fs.as_ref(), &self.state).unwrap().last().unwrap().id;
        undo::restore(self.fs.as_ref(), &self.state, entry).unwrap();
    }

    /// Queues `order`, whose sheet named nothing.
    pub fn start_unnamed(&self, order: Order) -> Arc<Follow> {
        self.store.queue(order, None).unwrap()
    }

    /// Waits until `follow` ends and its row is recorded.
    pub fn end(&self, follow: &Follow) -> Result<()> {
        wait("the end", || follow.is_ended() && self.installer.is_idle());
        let ended = if let Phase::Ended(ended) = follow.look().phase { Some(ended) } else { None };
        ended.unwrap()
    }

    /// Runs a script of `lines` to its end.
    pub fn run(&self, lines: &[Line<'_>]) -> Result<()> {
        let ended = self.end(&self.start(order("Sample", "Sample.zip", lines)));
        assert_eq!(self.aside(), [""; 0], "nothing stays aside");
        ended
    }

    pub fn failure(&self, lines: &[Line<'_>]) -> Failure {
        self.run(lines).unwrap_err().failure
    }
}

/// Acts once, at the first operation `pick` matches.
pub(super) fn once(act: Act, pick: impl Fn(Op) -> bool + Send + Sync + 'static) -> Moment {
    let has_acted = std::sync::atomic::AtomicBool::new(false);
    Box::new(move |op| (pick(op) && !has_acted.swap(true, Ordering::Relaxed)).then_some(act))
}

#[test]
fn the_downloads_of_a_run_share_its_bound() {
    let rig = rig("load");
    let link = format!("{SITE}/x");
    for length in [Some(6), None] {
        rig.system.sites.serve(&link, Site::Body { bytes: b"123456".into(), length });
        let transfer = rig.state.unlisted(Job::new(Kind::Install, Subject::Name("Sample".into())));
        let load = Load::of(0, 11);
        let (system, fs, state) = (rig.system.as_ref(), &rig.fs, &rig.state);
        let web = Web { system, fs, state, transfer: &transfer, load: &load };
        assert_eq!((web.download(&link, "/one"), load.bytes_left()), (Ok(()), 5), "{length:?}");
        assert_eq!(web.download(&link, "/two").unwrap_err().failure, Failure::ScriptBytes, "{length:?}");
        assert_eq!(rig.card(), ["one=123456"], "{length:?}");
    }
    // A body without an end stops at the bound.
    rig.system.sites.serve(&link, Site::Body { bytes: vec![7; 8 << 20], length: None });
    let transfer = rig.state.unlisted(Job::new(Kind::Install, Subject::Name("Sample".into())));
    let (system, fs, state) = (rig.system.as_ref(), &rig.fs, &rig.state);
    let web = Web { system, fs, state, transfer: &transfer, load: &Load::of(0, 1 << 20) };
    assert_eq!(web.download(&link, "/two").unwrap_err().failure, Failure::ScriptBytes);
    assert!(transfer.done() <= 2 << 20, "{}", transfer.done());
}
