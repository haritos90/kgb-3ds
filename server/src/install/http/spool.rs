//! Spooled package uploads queued behind a running install.

use std::net::IpAddr;
use std::sync::Arc;

use super::super::crowd::Crowd;
use super::super::prefix::{Checked, Prefix};
use super::super::{Origin, Queued, Warnings};
use super::{add_warnings, is_final, received};
use crate::cia;
use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::{Connection, Reply, Status};
use crate::json::Object;
use crate::platform::Package;
use crate::pump::{self, Buffer, Sink};
use crate::signature::Release;
use crate::state::{Active, Claimed, Job, Kind, Subject, UploadTag};
use crate::title_id;
use crate::undo::Room;
use crate::upload::{self, End, Limited, Span};
use crate::{card, card::FAT_FILE_MAX_BYTES, card::dirs::QUEUE};

/// Where a spooled range left its upload.
pub(super) enum Spooled {
    /// Whole, and queued at this place with its warnings.
    Queued(usize, Warnings),
    /// The next range starts at this byte.
    Received(u64),
}

/// A spool file and the upload it holds.
pub(super) struct Spool<'a> {
    pub file: &'a str,
    pub name: &'a str,
    pub span: Option<Span>,
    /// What vouches for it, should it be this app.
    pub release: Option<Release>,
}

impl Spool<'_> {
    /// Its upload, named by the package.
    fn job(&self) -> Job {
        Job::new(Kind::Upload, Subject::Name(self.name.into()))
    }
}

/// Plans room for `coming` bytes of a spool.
fn room(runtime: &Runtime, coming: u64) -> Result<Arc<Room<'static>>> {
    Room::admit(&runtime.card, &runtime.state, coming, Failure::SpoolFull)
}

pub(super) fn fits(runtime: &Runtime, total: Option<u64>) -> Result<()> {
    if total.is_some_and(|n| n > FAT_FILE_MAX_BYTES) {
        return Err(Failure::SpoolFatLimit.into());
    }
    room(runtime, total.unwrap_or(0)).map(drop)
}

/// Starts a spool file with the bytes read so far.
#[optimize(size)]
pub(super) fn start(
    runtime: &Runtime,
    connection: &mut Connection,
    mut prefix: Prefix,
    size: u64,
    total: Option<u64>,
    to: &Spool,
    claimed: &Claimed,
) -> Result<Spooled> {
    let peer = connection.peer;
    card::ensure_dirs(runtime.card.as_ref(), QUEUE)?;
    let coming = total.unwrap_or(0);
    let room = room(runtime, coming)?;
    let sink = Sink::File(room.file(runtime.fs.as_ref(), to.file, 0, coming)?);
    let most = total.is_none().then(|| room.most().saturating_sub(prefix.length as u64));
    let active = runtime.state.begin_from(peer, to.job(), size, 0);
    let versions = prefix.versions(runtime.system.as_ref());
    runtime.installer.mark_transfer(&active.transfer, &prefix, versions);
    let seed = prefix.seed.take();
    let head = Some((prefix.buffer, prefix.length));
    let spooled = pump_into(runtime, connection, (sink, head), most, &active, to, seed);
    pass_on(active, &spooled, claimed, to, peer);
    spooled
}

/// Restores warnings and seed watch from a spooled prefix.
fn resume_spool_head(
    runtime: &Runtime,
    file: &str,
    name: &str,
    offset: u64,
) -> (Option<usize>, Option<cia::SeedWatch>) {
    let Ok(opened) = runtime.fs.open(file) else { return (None, None) };
    let mut reader = pump::Reader { file: opened, offset: 0, remaining: offset };
    let Ok(prefix) = Prefix::read(&mut reader, name) else { return (None, None) };
    let versions = prefix.versions(runtime.system.as_ref());
    let dsiware = runtime.installer.dsiware_past(prefix.title, versions);
    let seed = (prefix.package == Package::Cia && !title_id::is_dsiware(prefix.title))
        .then(|| cia::SeedWatch::resume(runtime.fs.as_ref(), file, offset))
        .flatten();
    (dsiware, seed)
}

/// Appends a later range to its spool file.
#[optimize(size)]
pub(super) fn append(
    runtime: &Runtime,
    connection: &mut Connection,
    span: Span,
    to: &Spool,
    claimed: &Claimed,
) -> Result<Spooled> {
    let (dsiware, seed) = resume_spool_head(runtime, to.file, to.name, span.start);
    let peer = connection.peer;
    let active = (runtime.state.resume_held(&to.job(), claimed.lease, peer, span.total, span.start))
        .unwrap_or_else(|| runtime.state.begin_from(peer, to.job(), span.total, span.start));
    if active.transfer.dsiware().is_none() {
        active.transfer.set_dsiware(dsiware);
    }
    if seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) {
        active.transfer.set_needs_seed(true);
    }
    let coming = span.total - span.start;
    let spooled = room(runtime, coming).and_then(|room| {
        let file = room.file(runtime.fs.as_ref(), to.file, span.start, coming)?;
        pump_into(runtime, connection, (Sink::File(file), None), None, &active, to, seed)
    });
    pass_on(active, &spooled, claimed, to, peer);
    spooled
}

/// Holds a spool's row between ranges; the install row follows.
fn pass_on(mut active: Active, spooled: &Result<Spooled>, claimed: &Claimed, to: &Spool, peer: IpAddr) {
    let holds = matches!(spooled, Ok(Spooled::Received(_))) || matches!(spooled, Err(fault) if !is_final(fault));
    if holds {
        if let (Some(tag), Some(span)) = (&claimed.tag, to.span) {
            active.bind_lease(claimed.claim.hold_part(span.total, peer, tag.clone(), Some(to.file.into())));
        }
        active.hold();
    } else {
        claimed.claim.release_part();
        active.hand_over();
    }
}

/// Streams the body into the spool; queues it once whole.
#[optimize(size)]
fn pump_into(
    runtime: &Runtime,
    connection: &mut Connection,
    (sink, prefix): (Sink, Option<(Buffer, usize)>),
    most: Option<u64>,
    active: &Active,
    to: &Spool,
    mut seed: Option<cia::SeedWatch>,
) -> Result<Spooled> {
    let held = prefix.as_ref().map_or(0, |(_, length)| *length as u64);
    let mut limited = Limited::for_card(connection, most, active.transfer.done() + held);
    let mut watched = Checked::new(&mut limited, None, seed.as_mut(), Some(&active.transfer));
    let (result, sink) = match prefix {
        Some(head) => pump::upload_prefixed(
            runtime.system.as_ref(),
            Some(runtime.state.as_ref()),
            &active.transfer,
            head,
            &mut watched,
            sink,
        ),
        None => {
            pump::upload(runtime.system.as_ref(), Some(runtime.state.as_ref()), &active.transfer, &mut watched, sink)
        }
    };
    match upload::finish(result, sink, &active.transfer, to.span) {
        End::Whole => {}
        End::Part(next) => return Ok(Spooled::Received(next)),
        End::Broken(fault) | End::Unsaved(fault) => return Err(fault),
    }
    let target = if to.span.is_some() {
        let target = runtime.installer.queue_file(to.name);
        runtime.fs.rename(to.file, &target)?;
        target
    } else {
        to.file.to_string()
    };
    let warnings = Warnings {
        dsiware: active.transfer.dsiware(),
        needs_seed: seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) || active.transfer.needs_seed(),
    };
    let done = active.transfer.done();
    let queued = runtime.installer.enqueue(Queued {
        path: target.clone(),
        name: to.name.into(),
        size: done,
        origin: Origin::Spool,
        release: to.release.clone(),
        crowd: Crowd::alone(),
        warnings,
    });
    match queued {
        Ok(position) => Ok(Spooled::Queued(position, warnings)),
        Err(fault) => {
            card::discard(runtime.fs.as_ref(), &target);
            Err(fault)
        }
    }
}

/// Answers a spooled range; a final failure drops it.
#[optimize(size)]
pub(super) fn respond(
    runtime: &Runtime,
    spooled: Result<Spooled>,
    file: &str,
    claimed: &Claimed,
) -> Result<Reply<'static>> {
    match spooled {
        Ok(Spooled::Queued(position, warnings)) => {
            let body = Object::new().bool("queued", true).number("position", position as u64);
            Ok(Reply::json(Status::ACCEPTED, add_warnings(body, warnings)))
        }
        Ok(Spooled::Received(next)) => Ok(received(next, claimed.tag.as_ref().map_or("", UploadTag::as_str))),
        Err(fault) => {
            if is_final(&fault) {
                card::discard(runtime.fs.as_ref(), file);
            }
            Err(fault)
        }
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests {
    use std::io::{self, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::config::Settings;
    use crate::host::{HostFs, HostSystem};
    use crate::http::Deadlines;
    use crate::install::Installer;
    use crate::install::prefix::cia;
    use crate::lock::LockExt;
    use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
    use crate::pump::BUFFER_SIZE;
    use crate::state::{State, UploadAsk, install_claim_key};
    use crate::storage::joined::Storages;

    struct RecordingFs {
        inner: HostFs,
        writes: Arc<Mutex<Vec<(u64, usize)>>>,
    }

    struct RecordingFile {
        offset: u64,
        inner: Box<dyn FileWrite>,
        writes: Arc<Mutex<Vec<(u64, usize)>>>,
    }

    impl FileWrite for RecordingFile {
        fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
            self.writes.locked().push((self.offset, buffer.len()));
            self.offset += buffer.len() as u64;
            self.inner.write(buffer)
        }

        fn finish(self: Box<Self>) -> io::Result<()> {
            self.inner.finish()
        }
    }

    impl Fs for RecordingFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.inner.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.inner.list(path, each)
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            self.inner.open(path)
        }
        fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            let inner = self.inner.create(path, size)?;
            Ok(Box::new(RecordingFile { offset: 0, inner, writes: self.writes.clone() }))
        }
        fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            let offset = self.inner.stat(path)?.size;
            let inner = self.inner.append(path, size)?;
            Ok(Box::new(RecordingFile { offset, inner, writes: self.writes.clone() }))
        }
        fn mkdir(&self, path: &str) -> io::Result<()> {
            self.inner.mkdir(path)
        }
        fn remove_file(&self, path: &str) -> io::Result<()> {
            self.inner.remove_file(path)
        }
        fn remove_dir(&self, path: &str) -> io::Result<()> {
            self.inner.remove_dir(path)
        }
        fn rename(&self, from: &str, to: &str) -> io::Result<()> {
            self.inner.rename(from, to)
        }
        fn space(&self) -> io::Result<Space> {
            self.inner.space()
        }
    }

    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn connected(body: Vec<u8>) -> io::Result<(Connection, std::thread::JoinHandle<io::Result<()>>)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        let (served, peer) = listener.accept()?;
        let sender = std::thread::spawn(move || {
            let head = format!("PUT / HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", body.len());
            client.write_all(head.as_bytes())?;
            for chunk in body.chunks(22_712) {
                client.write_all(chunk)?;
            }
            Ok(())
        });
        served.set_nonblocking(true)?;
        let mut conn =
            Connection::new(Arc::new(served), peer.ip(), Arc::new(HostSystem::default()), Deadlines::default());
        conn.request().map_err(|fault| io::Error::other(format!("{fault:?}")))?;
        Ok((conn, sender))
    }

    #[test]
    fn spool_start_and_append_keep_card_writes_aligned() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/spool-unit/align");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("3ds/kgb/queue")).unwrap();
        let writes = Arc::new(Mutex::new(Vec::new()));
        let fs: Arc<dyn Fs> = Arc::new(RecordingFs { inner: HostFs::new(&root).unwrap(), writes: writes.clone() });
        let system = Arc::new(HostSystem::default());
        let state = State::new(Settings::default());
        let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
        let _hold = installer.hold().unwrap();
        let runtime = Runtime::new(system, Arc::new(Storages::new(fs.clone())), state.clone(), installer.clone(), 0);
        let mut package = cia(0x0004000000000100);
        package.extend((0..BUFFER_SIZE * 4 + 9_123).map(|i| (i % 241) as u8));
        let split = 150_000usize;
        let part_file = installer.part_spool("Game.cia");
        let key = install_claim_key("Game.cia");

        let (mut conn1, tx1) = connected(package[..split].to_vec()).unwrap();
        let prefix = Prefix::read(&mut conn1, "Game.cia").unwrap();
        let span1 = Span { start: 0, end: split as u64 - 1, total: package.len() as u64 };
        let ask1 = UploadAsk::Start { peer: conn1.peer, token: Some("tok"), is_ranged: true };
        let claimed1 = state.claim_upload(&key, None, ask1, String::new).unwrap();
        let to1 = Spool { file: &part_file, name: "Game.cia", span: Some(span1), release: None };
        let res1 =
            start(&runtime, &mut conn1, prefix, package.len() as u64, Some(package.len() as u64), &to1, &claimed1);
        tx1.join().unwrap().unwrap();
        drop(claimed1);
        assert!(matches!(res1.unwrap(), Spooled::Received(n) if n == split as u64));
        let first_writes = std::mem::take(&mut *writes.lock().unwrap());
        assert_eq!(first_writes, [(0, BUFFER_SIZE), (BUFFER_SIZE as u64, split - BUFFER_SIZE)]);

        let (mut conn2, tx2) = connected(package[split..].to_vec()).unwrap();
        let span2 = Span { start: split as u64, end: package.len() as u64 - 1, total: package.len() as u64 };
        let ask2 = UploadAsk::Resume { peer: conn2.peer, total: package.len() as u64, token: Some("tok") };
        let claimed2 = state.claim_upload(&key, None, ask2, String::new).unwrap();
        let to2 = Spool { file: &part_file, name: "Game.cia", span: Some(span2), release: None };
        let res2 = append(&runtime, &mut conn2, span2, &to2, &claimed2);
        tx2.join().unwrap().unwrap();
        assert!(matches!(res2.unwrap(), Spooled::Queued(_, _)));
        let next_writes = writes.lock().unwrap().clone();
        let first_goal = BUFFER_SIZE - (split % BUFFER_SIZE);
        assert_eq!(next_writes[0], (split as u64, first_goal));
        for &(offset, len) in &next_writes[1..next_writes.len() - 1] {
            assert_eq!(offset % BUFFER_SIZE as u64, 0, "misaligned spool resume write at {offset}");
            assert_eq!(len, BUFFER_SIZE, "short mid-stream spool resume write: {len}");
        }
        let queued = std::fs::read_dir(root.join("3ds/kgb/queue"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.is_file())
            .unwrap();
        assert_eq!(std::fs::read(queued).unwrap(), package);
        installer.stop();
    }
}
