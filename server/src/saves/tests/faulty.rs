//! A card that fails or reacts where told.

use std::io;
use std::sync::Mutex;

use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Open,
    Create,
    Mkdir,
    RemoveFile,
    RemoveDir,
    Rename,
    Space,
}

type Hook = Box<dyn Fn() + Send + Sync>;

struct Rule {
    op: Op,
    suffix: String,
    /// None fails the call.
    hook: Option<Hook>,
}

pub(super) struct Faulty {
    inner: HostFs,
    rules: Mutex<Vec<Rule>>,
}

impl Faulty {
    pub fn new(inner: HostFs) -> Faulty {
        Faulty { inner, rules: Mutex::default() }
    }

    /// Fails `op` on paths that end in `suffix`.
    pub fn fail(&self, op: Op, suffix: &str) {
        self.rules.locked().push(Rule { op, suffix: suffix.to_string(), hook: None });
    }

    /// Runs `hook` when `op` meets a path ending in `suffix`.
    pub fn on(&self, op: Op, suffix: &str, hook: impl Fn() + Send + Sync + 'static) {
        self.rules.locked().push(Rule { op, suffix: suffix.to_string(), hook: Some(Box::new(hook)) });
    }

    fn meet(&self, op: Op, path: &str) -> io::Result<()> {
        let rules = self.rules.locked();
        let hit: Vec<&Rule> = rules.iter().filter(|rule| rule.op == op && path.ends_with(&rule.suffix)).collect();
        if hit.iter().any(|rule| rule.hook.is_none()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        hit.iter().filter_map(|rule| rule.hook.as_ref()).for_each(|hook| hook());
        Ok(())
    }
}

impl Fs for Faulty {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.meet(Op::Open, path)?;
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.meet(Op::Create, path)?;
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.meet(Op::Mkdir, path)?;
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.meet(Op::RemoveFile, path)?;
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.meet(Op::RemoveDir, path)?;
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.meet(Op::Rename, from)?;
        self.meet(Op::Rename, to)?;
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.meet(Op::Space, "")?;
        self.inner.space()
    }
}
