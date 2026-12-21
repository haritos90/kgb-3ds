use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use server::platform::{Threads, Worker};

use super::{StatusSampler, StatusSnapshot};
use crate::platform::Battery;
use crate::tests::Gate;

struct Threaded {
    spawns: AtomicUsize,
}

impl Threaded {
    fn new() -> Threaded {
        Threaded { spawns: AtomicUsize::new(0) }
    }
}

impl Threads for Threaded {
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn spawn(&self, _worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        self.spawns.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(work);
        Ok(())
    }
}

struct Refusing;

impl Threads for Refusing {
    fn spawn(&self, _worker: Worker, _work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        Err(io::Error::other("full"))
    }
}

fn wait_until(done: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn overlapping_status_polls_coalesce_and_publish_snapshot() {
    let sampler = Arc::new(StatusSampler::default());
    let threads = Threaded::new();
    let gate = Arc::new(Gate::open());
    gate.close();
    let notified = Arc::new(AtomicBool::new(false));

    let (gate_bg, done_bg, sampler_bg) = (gate.clone(), notified.clone(), sampler.clone());
    assert!(sampler.poll(
        &threads,
        move |_| {
            gate_bg.pass();
            StatusSnapshot {
                has_wifi: true,
                ip: "192.168.1.44".into(),
                network: Some("HomeNet".into()),
                battery: Battery { level: Some(77), is_charging: true },
                heat: Some(31),
                has_power: true,
            }
        },
        move || {
            assert!(!sampler_bg.is_busy(), "working flag cleared before callback");
            done_bg.store(true, Ordering::Release);
        },
    ));
    wait_until(|| gate.calls() == 1, "first status poll never started");
    assert!(sampler.is_busy());

    // Overlapping polls while in flight return false without spawning.
    assert!(!sampler.poll(&threads, |_| StatusSnapshot::default(), || {}));
    assert_eq!(threads.spawns.load(Ordering::Relaxed), 1);
    assert!(sampler.take_if_newer(0).is_none());

    gate.release();
    wait_until(|| notified.load(Ordering::Acquire), "status poll never finished");
    let (stamp, snap) = sampler.take_if_newer(0).expect("snapshot published");
    assert_eq!(stamp, 1);
    assert_eq!(snap.ip, "192.168.1.44");
    assert_eq!(snap.network.as_deref(), Some("HomeNet"));
    assert_eq!(snap.battery, Battery { level: Some(77), is_charging: true });
    assert_eq!(snap.heat, Some(31));
    assert!(sampler.take_if_newer(stamp).is_none());
}

#[test]
fn refused_or_panicking_poll_clears_working_flag() {
    let sampler = Arc::new(StatusSampler::default());
    assert!(!sampler.poll(&Refusing, |_| StatusSnapshot::default(), || {}));
    assert!(!sampler.poll_lid(&Refusing, || false));

    let threads = Threaded::new();
    assert!(sampler.poll(&threads, |_| panic!("boom"), || {}));
    wait_until(|| !sampler.working.load(Ordering::Acquire), "working flag not cleared after panic");

    // Subsequent poll runs cleanly after a panic.
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    assert!(sampler.poll(
        &threads,
        |_| StatusSnapshot { ip: "192.168.1.12".into(), ..StatusSnapshot::default() },
        move || flag.store(true, Ordering::Release),
    ));
    wait_until(|| done.load(Ordering::Acquire), "recovery poll never finished");
    assert_eq!(sampler.ip(), "192.168.1.12");
}

#[test]
fn lid_probes_coalesce_and_update_atomic_state() {
    let sampler = Arc::new(StatusSampler::default());
    assert!(sampler.is_lid_open());
    let threads = Threaded::new();
    let gate = Arc::new(Gate::open());
    gate.close();

    let gate_bg = gate.clone();
    assert!(sampler.poll_lid(&threads, move || {
        gate_bg.pass();
        false
    }));
    wait_until(|| gate.calls() == 1, "lid probe never started");
    assert!(!sampler.poll_lid(&threads, || true));
    assert_eq!(threads.spawns.load(Ordering::Relaxed), 1);
    assert!(sampler.is_lid_open());

    gate.release();
    wait_until(|| !sampler.is_lid_open(), "lid state never updated");
}

#[test]
fn sync_lid_refresh_updates_immediately_fences_stale_async_poll_and_falls_back() {
    let sampler = Arc::new(StatusSampler::default());
    let threads = Threaded::new();
    let gate = Arc::new(Gate::open());
    gate.close();

    // Async poll starts before lid closes and stalls on gate.
    let gate_bg = gate.clone();
    assert!(sampler.poll_lid(&threads, move || {
        gate_bg.pass();
        true
    }));
    wait_until(|| gate.calls() == 1, "lid probe never started");

    // Synchronous read observes closed lid immediately.
    assert_eq!(sampler.refresh_lid_now(|| Some(false)), Some(false));
    assert!(!sampler.is_lid_open());

    // Releasing stale async poll must not overwrite fresher state.
    gate.release();
    wait_until(|| !sampler.lid_working.load(Ordering::Acquire), "async lid probe never finished");
    assert!(!sampler.is_lid_open());

    // Failed IPC returns none and leaves cache and generation intact.
    let before = sampler.lid_state.load(Ordering::Acquire);
    assert_eq!(sampler.refresh_lid_now(|| None), None);
    assert_eq!(sampler.lid_state.load(Ordering::Acquire), before);
    assert!(!sampler.is_lid_open());
    assert_eq!(sampler.refresh_lid_now(|| Some(true)), Some(true));
    assert!(sampler.is_lid_open());
}
