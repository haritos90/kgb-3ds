//! The listener and its pool of workers.

pub mod anchors;
pub mod backoff;
mod closing;
pub mod dns;
pub mod https;
mod ip;
mod queue;
mod ready;
pub mod silence;
mod stats;
pub(crate) mod stopping;
pub mod tls12;
pub mod tls13;
pub mod udp;
pub mod waits;

use std::cell::Cell;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::ctx::Runtime;
use crate::http::{Connection, Deadlines};
use crate::install::Installer;
use crate::lock::{CondvarExt, LockExt};
use crate::mdns::{GROUP, Responder, Service};
use crate::period::WORKER_REST;
use crate::platform::{Io, SIZED_SOCKET_BYTES, Sockets, System, Worker};
use crate::router::{Next, answer};
use crate::state::Note;
use crate::state::{Counter, State};
use crate::storage::joined::Storages;
use closing::Closing;
pub use ip::{ShownIp, ip_text};
use queue::{Pending, Queue, WORKERS};
use ready::is_ready;
use silence::Silence;
use stopping::Exited;
use waits::{
    ACCEPT_RENEW, ACCEPT_RETRY, Deadline, IDLE_LINGER_TIMEOUT, KEEP_ALIVE_TIMEOUT, LINGER_TIMEOUT, QUEUE_TIMEOUT,
    STOP_TIMEOUT, SWEEP, WAITING_CHECK, Wake,
};

/// The answer to a connection past the waiting ones.
const BUSY_REPLY: &[u8] =
    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nRetry-After: 1\r\nConnection: close\r\n\r\n";
/// Accept errors in a row before the listener is dead.
const MAX_ACCEPT_FAILURES: u32 = 20;

/// How long the server waits; tests pass their own.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub http: Deadlines,
    /// For a connection to get a worker.
    pub queue: Duration,
    /// For a client to read the last reply.
    pub linger: Duration,
    /// For a kept connection's next request.
    pub keep_alive: Duration,
    /// How often an idle connection looks for others waiting.
    pub check: Duration,
    /// For the accept thread, as the server stops.
    pub stop: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        let (queue, linger, keep_alive) = (QUEUE_TIMEOUT, LINGER_TIMEOUT, KEEP_ALIVE_TIMEOUT);
        Self { http: Deadlines::default(), queue, linger, keep_alive, check: WAITING_CHECK, stop: STOP_TIMEOUT }
    }
}

/// The listener's workers and the connections they hold.
struct Pool {
    context: Runtime,
    timeouts: Timeouts,
    dead: AtomicBool,
    /// Set once the listener closed.
    accept_exited: Exited,
    silence: Silence,
    queue: Mutex<Queue>,
    wake: Condvar,
    connections: Mutex<Vec<(u64, Arc<TcpStream>)>>,
    closing: Closing,
    /// Ends the accept wait early, to tend closing connections.
    rouse: Arc<AtomicBool>,
    next: Counter,
    /// Numbers each worker, for the debug log.
    hired: AtomicU32,
}

impl Pool {
    /// Tells the pages whether a connection waits for a worker.
    fn note_crowd(&self, queue: &Queue) -> bool {
        let is_crowded = queue.is_crowded(self.context.state.era());
        self.context.set_crowded(is_crowded);
        is_crowded
    }

    /// Whether another waits for the worker that serves `peer`.
    fn wants_worker_of(&self, peer: IpAddr) -> bool {
        self.queue.locked().wants_worker_of(peer, self.context.state.era())
    }

    /// A request of `peer` was let in: its share ends.
    fn let_in(&self, peer: IpAddr) {
        let mut queue = self.queue.locked();
        queue.let_in(peer, self.context.state.era());
        self.note_crowd(&queue);
        let is_awaited = !queue.waiting.is_empty();
        drop(queue);
        if is_awaited {
            self.wake.notify_all();
        }
    }
}

pub struct Server {
    pool: Arc<Pool>,
    mdns: Option<Responder>,
}
/// A listener, and the buffer sizes it took.
struct Bound {
    listener: TcpListener,
    buffers: (u32, u32),
}
/// Opens the listener with the socket buffers asked for.
fn bind(system: &dyn Sockets, io: Io, state: &State, port: u16) -> io::Result<Bound> {
    let fit = |bytes: u32| if SIZED_SOCKET_BYTES.contains(&bytes) { bytes } else { 0 };
    let buffers @ (receive, send) = (fit(io.receive_bytes()), fit(io.send_bytes()));
    if buffers != (0, 0) {
        match system.listen_sized(port, receive, send) {
            Ok(listener) => return Ok(Bound { listener, buffers }),
            Err(error) => state.log(Note::sized_sockets_unavailable(&error)),
        }
    }
    let listener = system.listen_sized(port, 0, 0)?;
    Ok(Bound { listener, buffers: (0, 0) })
}
/// Answers Bonjour when it is on and the address real.
fn announce(context: &Runtime, ip: &str) -> Option<Responder> {
    let settings = context.state.settings();
    let ip = ip.parse::<Ipv4Addr>().ok().filter(|ip| settings.has_mdns && !ip.is_loopback() && !ip.is_unspecified())?;
    let service = Service { ip, port: context.port, has_web_page: settings.has_web_page };
    Responder::start(
        &context.system,
        context.state.clone(),
        service,
        GROUP.port(),
        GROUP,
        context.host.clone(),
        context.system.dns_servers(),
    )
    .map_err(|error| context.state.log(Note::bonjour_unavailable(&error)))
    .ok()
}
impl Server {
    /// Serves `storages` on `port`, NAND read-only; installs through `installer`.
    pub fn start(
        system: Arc<dyn System>,
        storages: Arc<Storages>,
        state: Arc<State>,
        installer: Arc<Installer>,
        port: u16,
    ) -> io::Result<Self> {
        Self::start_with(system, storages, state, installer, port, Timeouts::default())
    }
    /// Like `start`, waiting as `timeouts` say.
    pub fn start_with(
        system: Arc<dyn System>,
        storages: Arc<Storages>,
        state: Arc<State>,
        installer: Arc<Installer>,
        port: u16,
        timeouts: Timeouts,
    ) -> io::Result<Self> {
        let Bound { listener, buffers } = bind(system.as_ref(), system.io(), &state, port)?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let pool = Arc::new(Pool {
            context: Runtime::new(system, storages, state, installer, port).over(buffers),
            timeouts,
            dead: AtomicBool::new(false),
            accept_exited: Exited::default(),
            silence: Silence::default(),
            queue: Mutex::default(),
            wake: Condvar::new(),
            connections: Mutex::new(Vec::new()),
            closing: Closing::default(),
            rouse: Arc::default(),
            next: Counter::new(1),
            hired: AtomicU32::new(0),
        });
        // Dropping the server stops the threads started so far.
        let mut server = Self { pool: pool.clone(), mdns: None };
        let pool_context = &pool.context;
        let worker_pool = pool.clone();
        let started = hire(&pool)
            .and_then(|()| pool_context.system.spawn(Worker::Accept, Box::new(move || accept(&worker_pool, listener))));
        if started.is_err() {
            // No accept thread will tell the stop it ended.
            pool.accept_exited.set();
        }
        started?;
        let ip = pool_context.system.info().ip;
        pool_context.state.set_listening(Some(format!("{ip}:{port}")));
        server.mdns = announce(pool_context, &ip);
        Ok(server)
    }
    pub fn port(&self) -> u16 {
        self.pool.context.port
    }
    /// The listener's receive and send buffer; zero is the system's.
    pub fn buffers(&self) -> (u32, u32) {
        self.pool.context.buffers
    }
    /// What its silent clients tell; a new server starts afresh.
    pub fn silence(&self) -> &Silence {
        &self.pool.silence
    }
    /// Bonjour name, while it is being answered.
    pub fn host(&self) -> Option<String> {
        self.pool.context.host.locked().clone()
    }
    /// Connections closing while their client reads the last reply.
    pub fn lingering(&self) -> usize {
        self.pool.closing.length()
    }
    /// False once the listener failed and a restart is needed.
    pub fn is_alive(&self) -> bool {
        !self.pool.dead.load(Ordering::Acquire)
    }
    /// Tells every thread to end, and calls no socket.
    pub fn halt(&self) {
        let pool = &self.pool;
        if !pool.context.stop() {
            return;
        }
        pool.rouse.store(true, Ordering::Release);
        pool.context.state.wake_watchers();
        if let Some(responder) = &self.mdns {
            responder.halt();
        }
    }
    /// Whether the listener and Bonjour have let go.
    pub fn has_stopped(&self) -> bool {
        self.pool.accept_exited.is_set() && self.mdns.as_ref().is_none_or(Responder::has_stopped)
    }
    /// Halts, then waits for the listener and Bonjour to end.
    pub fn stop(&self) {
        self.halt();
        let pool = &self.pool;
        // The accept thread does it too, but may be busy.
        end_connections(pool);
        pool.accept_exited.wait(pool.timeouts.stop);
        pool.closing.shut();
        pool.context.state.shelf().drop_query();
        if let Some(responder) = &self.mdns {
            responder.stop();
        }
        *pool.context.host.locked() = None;
        pool.context.state.set_listening(None);
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn release(pool: &Pool, id: u64) {
    let mut open = pool.connections.locked();
    if let Some(at) = open.iter().position(|(kept, _)| *kept == id) {
        open.swap_remove(at);
        drop(open);
        pool.context.state.connection_closed();
    }
}
/// Starts one more worker.
fn hire(pool: &Arc<Pool>) -> io::Result<()> {
    pool.queue.locked().live += 1;
    let worker = pool.clone();
    let id = pool.hired.fetch_add(1, Ordering::Relaxed);
    let hired = pool.context.system.spawn(Worker::Connection, Box::new(move || work(&worker, id)));
    if hired.is_err() {
        pool.queue.locked().live -= 1;
    }
    hired
}
fn accept(pool: &Arc<Pool>, listener: TcpListener) {
    let mut failures = 0;
    while !pool.context.is_stopped() {
        let heard = pool.context.system.readable(listener.as_raw_fd(), accept_deadline(pool), Wake::Idle(&pool.rouse));
        // The next server may want the port at once.
        if pool.context.is_stopped() {
            break;
        }
        pool.rouse.store(false, Ordering::Release);
        pool.closing.sweep();
        turn_away_stale(pool);
        pool.context.state.shelf().sweep(Instant::now());
        match heard {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => {
                pool.dead.store(true, Ordering::Release);
                break;
            }
        }
        let (stream, address) = match listener.accept() {
            Ok(accepted) => {
                failures = 0;
                accepted
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(_) => {
                failures += 1;
                if failures > MAX_ACCEPT_FAILURES {
                    pool.dead.store(true, Ordering::Release);
                    break;
                }
                std::thread::sleep(ACCEPT_RETRY);
                continue;
            }
        };
        if stream.set_nonblocking(true).is_err() {
            continue;
        }
        pool.context.system.tune(&stream);
        if !queue_up(pool, stream, address.ip()) {
            break;
        }
    }
    drop(listener);
    pool.accept_exited.set();
    // After a crash, requests begun may still finish.
    if pool.context.stop_flag().load(Ordering::Acquire) {
        end_connections(pool);
    }
}
/// Cuts every connection; the workers hear it and end.
fn end_connections(pool: &Pool) {
    let mut queue = pool.queue.locked();
    let waiting = std::mem::take(&mut queue.waiting);
    pool.note_crowd(&queue);
    let open: Vec<_> = pool.connections.locked().iter().map(|(_, stream)| stream.clone()).collect();
    drop(queue);
    pool.wake.notify_all();
    // A socket call may take long: no lock is held.
    for stream in open {
        let _ = stream.shutdown(Shutdown::Both);
    }
    for item in waiting {
        release(pool, item.id);
    }
}
/// The accept wait: short while connections close or queue up.
fn accept_deadline(pool: &Pool) -> Deadline {
    let is_tending = !pool.closing.is_empty() || !pool.queue.locked().waiting.is_empty();
    Deadline::after(if is_tending { SWEEP } else { ACCEPT_RENEW })
}
/// Answers 503 to connections that waited too long.
fn turn_away_stale(pool: &Pool) {
    let mut stale = Vec::new();
    let mut queue = pool.queue.locked();
    while let Some(item) = queue.waiting.pop_front_if(|item| item.since.elapsed() >= pool.timeouts.queue) {
        release(pool, item.id);
        stale.push(item.stream);
    }
    pool.note_crowd(&queue);
    drop(queue);
    stale.into_iter().for_each(|stream| turn_away(pool, stream));
}
/// Answers 503 and lets the client read it.
fn turn_away(pool: &Pool, stream: Arc<TcpStream>) {
    // Fits an empty socket; a departed client cannot be told.
    let _ = (&*stream).write_all(BUSY_REPLY);
    pool.closing.keep(stream, pool.timeouts.linger);
}
/// Hands `stream` to a worker; false once stopping.
fn queue_up(pool: &Arc<Pool>, stream: TcpStream, peer: IpAddr) -> bool {
    let (stream, id) = (Arc::new(stream), pool.next.add(1));
    let mut queue = pool.queue.locked();
    if pool.context.is_stopped() {
        return false;
    }
    if !queue.has_room(peer, pool.context.state.era()) {
        drop(queue);
        turn_away(pool, stream);
        return true;
    }
    pool.connections.locked().push((id, stream.clone()));
    pool.context.state.connection_opened();
    queue.waiting.push_back(Pending { id, stream, peer, since: Instant::now() });
    let needs_worker = queue.waiting.len() > queue.idle && queue.live < WORKERS;
    let is_crowded = pool.note_crowd(&queue);
    drop(queue);
    pool.wake.notify_one();
    if is_crowded {
        pool.context.state.wake_watchers();
    }
    // Without a free thread, the running workers take it.
    if needs_worker {
        hire(pool).unwrap_or_default();
    }
    true
}
fn work(pool: &Pool, worker: u32) {
    while let Some(item) = next_connection(pool) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| serve(pool, item, worker))) {
            pool.context.state.log(Note::handler_panic(panic_text(panic.as_ref())));
        }
    }
}
/// The next waiting connection; none ends the worker.
fn next_connection(pool: &Pool) -> Option<Pending> {
    let rest_until = Instant::now() + WORKER_REST;
    let mut queue = pool.queue.locked();
    loop {
        if pool.context.is_stopped() {
            break;
        }
        if let Some(item) = queue.take(pool.context.state.era()) {
            pool.note_crowd(&queue);
            return Some(item);
        }
        let rest = rest_until.saturating_duration_since(Instant::now());
        if rest.is_zero() && queue.live > 1 {
            break;
        }
        queue.idle += 1;
        // The last worker waits for good.
        queue = if queue.live > 1 { pool.wake.wait_timeout_locked(queue, rest) } else { pool.wake.wait_locked(queue) };
        queue.idle -= 1;
    }
    queue.live -= 1;
    None
}
/// First line of a panic's message.
pub fn panic_text(payload: &(dyn std::any::Any + Send)) -> Option<&str> {
    let text = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str));
    text.and_then(|body| body.lines().next())
}
/// Releases its connection on any exit; the socket lingers.
struct Held<'a> {
    pool: &'a Pool,
    id: u64,
    peer: IpAddr,
    stream: Arc<TcpStream>,
    /// How long the client may take to read the reply.
    linger: Duration,
}
impl Drop for Held<'_> {
    fn drop(&mut self) {
        release(self.pool, self.id);
        self.pool.queue.locked().leave(self.peer);
        self.pool.closing.keep(self.stream.clone(), self.linger);
        self.pool.rouse.store(true, Ordering::Release);
    }
}
#[optimize(size)]
fn serve(pool: &Pool, item: Pending, worker: u32) {
    let (peer, linger) = (item.peer, pool.timeouts.linger);
    let mut held = Held { pool, id: item.id, peer, stream: item.stream.clone(), linger };
    let connection = Connection::new(item.stream, item.peer, pool.context.system.clone(), pool.timeouts.http);
    let mut connection = connection.over(pool.context.buffers);
    let is_known = Cell::new(false);
    let let_in = || {
        if !is_known.replace(true) {
            pool.let_in(peer);
        }
    };
    let (mut answered, mut silent_since) = (None, Some(pool.context.state.now()));
    while is_ready(pool, &mut connection, &mut silent_since) {
        connection.set_crowded(pool.wants_worker_of(peer));
        let next = answer(&pool.context, &mut connection, &let_in);
        stats::note(&pool.context, &mut connection, worker);
        answered = Some(Instant::now());
        if next == Next::Close {
            break;
        }
    }
    // The console drops unsent bytes on close; they leave first.
    let is_fresh = answered.is_some_and(|at| at.elapsed() < WAITING_CHECK);
    held.linger = if is_fresh { pool.timeouts.linger } else { IDLE_LINGER_TIMEOUT };
}

#[cfg(test)]
mod tests;
