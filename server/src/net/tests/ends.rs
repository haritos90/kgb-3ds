//! How open connections end, and on which thread.

use super::shares::{Console, HALF, STRANGER, answered};
use super::*;
use crate::card::create_empty;
use crate::state::UploadTag;

/// Connections of one stranger that get a worker.
const SERVED: usize = WORKERS / 2;

/// Clients of `number` calls that each got a worker.
fn serve(console: &Console, number: usize) -> Vec<TcpStream> {
    let call = || {
        let client = console.call(STRANGER, HALF);
        wait_until(|| !console.is_anyone_waiting(), "a worker");
        client
    };
    (0..number).map(|_| call()).collect()
}

/// As `Console::on`, telling when the accept thread waits.
fn watched(name: &str, queue: Duration) -> (Console, Receiver<()>) {
    let (system, (told, waits)) = (HostSystem::default(), mpsc::channel());
    *system.on_idle.locked() = Some(told);
    (Console::on(system, name, queue), waits)
}

/// Holds the accept thread up, as slow card work would.
fn hold_up<'a>(pool: &'a Pool, waits: &Receiver<()>) -> impl Drop + use<'a> {
    waits.recv_timeout(PATIENCE).unwrap();
    let held = pool.closing.held();
    pool.rouse.store(true, Ordering::Release);
    wait_until(|| !pool.rouse.load(Ordering::Acquire), "the accept thread");
    held
}

/// The console's own end of its only connection.
fn only(pool: &Pool) -> Arc<TcpStream> {
    let served = pool.connections.locked().values().next().unwrap().clone();
    let is_read = || served.peek(&mut [0]).is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock);
    wait_until(is_read, "the worker's first read");
    served
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_halt_cuts_no_connection_and_a_stop_does_without_the_listener() {
    let (console, waits) = watched("net-unit-ends-stop", LONG);
    let pool = &console.server.pool;
    let _clients = serve(&console, 1);
    let served = only(pool);
    let busy = hold_up(pool, &waits);
    console.server.halt();
    let is_cut = served.peek(&mut [0]).is_ok();
    std::thread::scope(|scope| {
        scope.spawn(|| console.server.stop());
        at_once(|| console.empty());
        drop(busy);
    });
    assert!(!is_cut, "the halting thread called the socket service");
}

#[test]
fn a_halt_alone_ends_every_connection_and_worker() {
    let console = Console::new("net-unit-ends-halt");
    let _clients = serve(&console, SERVED);
    let _waiting = console.call(STRANGER, HALF);
    assert_eq!(console.held(), SERVED + 1);
    console.server.halt();
    at_once(|| console.empty());
    assert!(!console.is_anyone_waiting());
    wait_until(|| console.server.pool.queue.locked().live == 0, "the workers' end");
}

#[test]
fn a_halted_listener_goes_before_it_tends_anything() {
    let (console, waits) = watched("net-unit-ends-port", LONG);
    let pool = &console.server.pool;
    waits.recv_timeout(PATIENCE).unwrap();
    let _busy = pool.closing.held();
    console.server.halt();
    pool.accept_exited.wait(PATIENCE);
    assert!(pool.accept_exited.is_set(), "the port waits for the connections being closed");
}

#[test]
fn a_halted_listener_leaves_the_part_files_to_others() {
    let (console, waits) = watched("net-unit-ends-parts", LONG);
    let (pool, state) = (&console.server.pool, &console.server.pool.context.state);
    let (card, part) = (pool.context.card.as_ref(), "/left.bin.kgb-part");
    create_empty(card, part).unwrap();
    let busy = hold_up(pool, &waits);
    let claim = state.claim("/left.bin", None, false).unwrap();
    claim.hold_part(8, STRANGER.into(), UploadTag::Chosen("tok".into()), Some(part.into()));
    drop(claim);
    state.abandon_idle_parts();
    console.server.halt();
    drop(busy);
    pool.accept_exited.wait(PATIENCE);
    assert!(pool.accept_exited.is_set() && card.stat(part).is_ok(), "the port waits for the card");
    state.reap_abandoned(card);
    assert!(card.stat(part).is_err());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn nobody_waits_for_a_client_being_turned_away() {
    let (console, waits) = watched("net-unit-ends-stale", Duration::ZERO);
    let pool = &console.server.pool;
    let busy = hold_up(pool, &waits);
    let _clients = serve(&console, SERVED);
    let mut stale = console.call(STRANGER, HALF);
    let (looked, looks) = mpsc::channel();
    let is_free = std::thread::scope(|scope| {
        scope.spawn(|| turn_away_stale(pool));
        assert_eq!(answered(&mut stale), "HTTP/1.1 503");
        scope.spawn(|| looked.send(pool.queue.locked().live).unwrap());
        let is_free = looks.recv_timeout(PATIENCE).is_ok();
        drop(busy);
        is_free
    });
    assert!(is_free, "the queue is locked while a socket is written");
    assert_eq!(console.held(), SERVED);
}
