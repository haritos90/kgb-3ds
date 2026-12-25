//! Panics kept by a hook, then told at a start.

use std::cell::RefCell;
use std::io::{Seek, SeekFrom, Write};
use std::ops::Deref;
use std::panic::{self, AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Once};

use server::lock::LockExt;
use server::platform::Fs;

use super::*;
use crate::tests::{Bench, Fake, GuardedFs, ReadOnly, SlowFs, SpyFs, card, root, wait_until};
use crate::whole::FsExt;

thread_local! {
    /// Where this thread's panics go; none leaves them be.
    static FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// Whether this thread's last panic, once written, ended the app.
    static HAS_ENDED: Cell<bool> = const { Cell::new(false) };
    /// What a panic of this thread does while it waits.
    static REST: RefCell<Box<dyn FnMut()>> = RefCell::new(Box::new(thread::yield_now));
}

/// Writes `record` where the console's hook would.
fn add(file: &Path, record: &[u8]) {
    let mut file = std::fs::File::options().write(true).create(true).truncate(false).open(file).unwrap();
    let at = next_at(file.metadata().unwrap().len());
    file.seek(SeekFrom::Start(at)).unwrap();
    file.write_all(record).unwrap();
}

/// Where the panics of lanes apart go.
static LANES_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where the running thread's panic goes, if anywhere.
fn own_file() -> Option<PathBuf> {
    let is_lane = THREAD.get() == Some(Worker::Lane.as_str());
    FILE.with_borrow(Clone::clone).or_else(|| LANES_FILE.locked().clone().filter(|_| is_lane))
}

/// The kept panics on the card `name`, once hooked.
fn hooked(name: &str) -> PathBuf {
    static HOOKED: Once = Once::new();
    HOOKED.call_once(|| {
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |info| match own_file() {
            Some(file) => {
                let ending = AtomicBool::new(false);
                let write = |record: &[u8]| {
                    HAS_ENDED.set(ending.load(Ordering::Acquire));
                    add(&file, record);
                };
                keep(info, &ending, || REST.with_borrow_mut(|rest| rest()), write);
            }
            None => before(info),
        }));
    });
    root(name).join(PANICS_FILE.trim_start_matches('/'))
}

/// Runs `work`, which panics, with the card `name` in place.
pub fn panics(name: &str, work: impl FnOnce()) {
    FILE.set(Some(hooked(name)));
    assert!(catch_unwind(AssertUnwindSafe(work)).is_err());
    FILE.set(None);
}

/// The same for `work` whose lanes panic, not itself.
pub fn panics_apart(name: &str, work: impl FnOnce()) {
    *LANES_FILE.locked() = Some(hooked(name));
    work();
    *LANES_FILE.locked() = None;
}

/// A card one test holds alone: turns are shared.
pub struct Console {
    sd: Arc<dyn Fs>,
    _alone: MutexGuard<'static, ()>,
}

impl Deref for Console {
    type Target = Arc<dyn Fs>;

    fn deref(&self) -> &Arc<dyn Fs> {
        &self.sd
    }
}

/// An empty card `name` with the app's folder.
pub fn console(name: &str) -> Console {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.locked();
    let sd = card(name);
    sd.mkdirs(dirs::APP).unwrap();
    Console { sd, _alone: alone }
}

/// What the log holds about panics.
fn lines(bench: &Bench) -> Vec<String> {
    let locale = ui::Language::DEFAULT.locale();
    let all: Vec<String> = bench.app.state.with_log_since(0, |all| all.lines.map(|line| line.text(locale)).collect());
    all.into_iter().filter(|line| line.contains("PANIC") || line.starts_with("SAVE")).collect()
}

/// What the next start on `sd` logs about panics.
pub fn told(sd: &Arc<dyn Fs>) -> Vec<String> {
    let bench = Bench::on(sd.clone());
    tell(&bench.app);
    lines(&bench)
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn panics_of_a_worker_and_the_screen_thread_are_told_once_at_the_next_start() {
    let sd = console("panics-told");
    assert!(told(&sd).is_empty() && sd.stat(PANICS_FILE).is_err(), "nothing panicked");
    name_thread(SCREEN);
    let rows = [1, 2, 3];
    let (row, screen_line) = (rows.len() + 4, line!() + 1);
    panics("panics-told", || _ = rows[row]);
    let worker = thread::spawn(|| {
        name_thread(Worker::Lane.as_str());
        panics("panics-told", || panic!("no picture"));
    });
    worker.join().unwrap();
    let found = told(&sd);
    let version = server::VERSION;
    let screen = format!("PANIC earlier, screen at app/src/crash/tests.rs:{screen_line}:");
    assert!(found[0].starts_with(&screen), "{found:?}");
    assert!(
        found[0].ends_with(&format!(", {version}: index out of bounds: the len is 3 but the index is 7")),
        "{found:?}"
    );
    assert!(found[1].starts_with("PANIC earlier, lane at app/src/crash/tests.rs:"), "{found:?}");
    assert!(found[1].ends_with(&format!(", {version}: no picture")) && found.len() == 2, "{found:?}");
    assert!(told(&sd).is_empty(), "told again");
    panics("panics-told", || panic!("another"));
    assert_eq!(told(&sd).len(), 1, "only the new one is told");
}

#[test]
fn only_the_screens_panic_ends_the_app_and_before_the_card_is_written() {
    let _sd = console("panics-ending");
    for (name, is_last) in [(SCREEN, true), (Worker::Lane.as_str(), false), (SCREEN, true)] {
        name_thread(name);
        panics("panics-ending", || panic!("no picture"));
        assert_eq!(HAS_ENDED.get(), is_last, "{name}");
    }
}

#[test]
fn a_thread_without_a_name_and_a_panic_without_words_are_told_too() {
    let sd = console("panics-bare");
    panics("panics-bare", || panic::panic_any(7));
    let found = told(&sd);
    assert!(found[0].starts_with("PANIC earlier, unnamed at app/src/") && found.len() == 1, "{found:?}");
    assert!(found[0].ends_with(ui::Language::DEFAULT.text(Label::SaidNothing)), "{found:?}");
}

#[test]
fn a_long_message_is_cut_and_says_so() {
    let sd = console("panics-long");
    panics("panics-long", || panic!("{}", "é".repeat(BYTES)));
    assert_eq!(sd.stat(PANICS_FILE).unwrap().size, BYTES as u64);
    let found = told(&sd);
    let said = found[0].rsplit(": ").next().unwrap();
    assert!(said.starts_with("éééé") && said.ends_with("é…") && said.len() < BYTES, "{found:?}");
}

#[test]
fn only_the_last_panics_stay_on_the_card() {
    let sd = console("panics-many");
    let is_last = |found: &[String], n: usize| found.last().unwrap().ends_with(&format!(": number {n}"));
    for n in 0..MOST + 5 {
        panics("panics-many", || panic!("number {n}"));
    }
    assert_eq!(sd.stat(PANICS_FILE).unwrap().size, (MOST * BYTES) as u64);
    let found = told(&sd);
    assert!(found.len() == MOST && is_last(&found, MOST + 4), "the last is told: {found:?}");
    assert_eq!(sd.stat(PANICS_FILE).unwrap().size, (KEPT * BYTES) as u64);
    panics("panics-many", || panic!("number 99"));
    assert!(is_last(&told(&sd), 99));
    let kept = String::from_utf8(sd.read_all(PANICS_FILE).unwrap()).unwrap();
    assert!(kept.lines().count() == KEPT && kept.lines().all(|line| line.starts_with("old")), "{kept}");
    assert!(kept.lines().last().unwrap().trim_end().ends_with("number 99"), "{kept}");
}

#[test]
fn a_panic_is_told_once_although_the_card_is_full() {
    let sd = console("panics-full");
    panics("panics-full", || panic!("whole"));
    let slow = SlowFs::new(sd.sd.clone());
    let full: Arc<dyn Fs> = slow.clone();
    slow.refused.locked().push("create");
    let found = told(&full);
    assert!(found.len() == 2 && found[0].ends_with(": whole") && found[1].starts_with("SAVE panics: "), "{found:?}");
    assert!(told(&full).is_empty() && sd.stat(PANICS_FILE).is_err(), "told, so it went");
}

#[test]
fn a_panic_told_beside_an_old_file_that_stays_is_not_told_again() {
    let sd = console("panics-stuck");
    panics("panics-stuck", || panic!("whole"));
    let slow = SlowFs::new(sd.sd.clone());
    let stuck: Arc<dyn Fs> = slow.clone();
    slow.refused.locked().push("remove_file");
    let found = told(&stuck);
    assert!(found.len() == 2 && found[0].ends_with(": whole") && found[1].starts_with("SAVE panics: "), "{found:?}");
    assert!(told(&stuck).is_empty() && told(&sd).is_empty(), "told again");
}

#[test]
fn a_panic_on_a_locked_card_is_told_once_it_is_unlocked() {
    let sd = console("panics-locked");
    panics("panics-locked", || panic!("whole"));
    let locked = ReadOnly::card("panics-locked");
    for _ in 0..2 {
        let found = told(&locked);
        assert!(found.len() == 1 && found[0].starts_with("SAVE panics: "), "{found:?}");
    }
    let found = told(&sd);
    assert!(found.len() == 1 && found[0].ends_with(": whole"), "{found:?}");
    assert!(told(&sd).is_empty(), "told again");
}

#[test]
fn a_file_that_does_not_read_is_named_in_the_log() {
    let sd = console("panics-unread");
    panics("panics-unread", || panic!("whole"));
    let slow = SlowFs::new(sd.sd.clone());
    *slow.broken.locked() = Some(PANICS_FILE);
    let unread: Arc<dyn Fs> = slow;
    let found = told(&unread);
    assert!(found.len() == 1 && found[0].starts_with("SAVE panics: "), "{found:?}");
    assert_eq!(told(&sd).len(), 1, "told once it reads");
}

#[test]
fn a_damaged_record_is_passed_over_and_goes() {
    let sd = console("panics-damaged");
    panics("panics-damaged", || panic!("whole"));
    let whole = sd.read_all(PANICS_FILE).unwrap();
    let with = |at: usize, byte: u8| {
        let mut damaged = whole.clone();
        damaged[at] = byte;
        damaged
    };
    let gaps: Vec<usize> = whole.iter().enumerate().filter(|(_, byte)| **byte == b'\t').map(|(at, _)| at).collect();
    let damaged = [
        vec![0; BYTES],
        vec![0xff; BYTES],
        with(0, b'x'),
        with(3, b' '),
        with(gaps[1], 1),
        with(gaps[3], 1),
        with(BYTES - 1, 0),
        with(BYTES - 2, 0),
        with(BYTES - 2, 0x80),
    ];
    for (n, record) in damaged.iter().enumerate() {
        sd.write_all(PANICS_FILE, &[record, &whole[..], &whole[..BYTES / 2]].concat()).unwrap();
        let found = told(&sd);
        assert!(found.len() == 1 && found[0].ends_with(": whole"), "{n}: {found:?}");
        assert_eq!(sd.stat(PANICS_FILE).unwrap().size, BYTES as u64, "{n}: only the whole one stays");
    }
    // The next panic is written over what was cut off.
    sd.write_all(PANICS_FILE, &whole[..BYTES / 2]).unwrap();
    panics("panics-damaged", || panic!("after"));
    assert_eq!(sd.stat(PANICS_FILE).unwrap().size, BYTES as u64);
    let found = told(&sd);
    assert!(found.len() == 1 && found[0].ends_with(": after"), "{found:?}");
    sd.write_all(PANICS_FILE, &vec![b'x'; MOST * BYTES + 1]).unwrap();
    assert!(told(&sd).is_empty());
    assert_eq!(sd.stat(PANICS_FILE).unwrap().size, 0, "a file too large is begun anew");
}

#[test]
fn a_crash_text_of_a_former_version_is_named_once_and_stays() {
    let sd = console("panics-former");
    let logs = |name: &str| format!("{}/{name}", dirs::LOGS);
    sd.mkdirs(dirs::LOGS).unwrap();
    sd.write_all(&logs("crash.txt"), b"panicked at").unwrap();
    let found = told(&sd);
    let kept = found[0].strip_prefix("SAVE crash ").unwrap();
    assert!(found.len() == 1 && kept.starts_with(&logs("crash-")), "{found:?}");
    assert!(told(&sd).is_empty() && sd.stat(&logs("crash.txt")).is_err(), "named again");
    assert_eq!(sd.read_all(kept).unwrap(), b"panicked at");
}

#[test]
fn panics_are_told_off_the_screen_thread() {
    let raw = console("panics-apart");
    panics("panics-apart", || panic!("no picture"));
    let fake = Fake::new();
    fake.lanes_apart.store(true, Ordering::Relaxed);
    let bench = Bench::on_fake(GuardedFs::wrapping(raw.sd.clone(), fake.guard.clone()), fake);
    bench.fake.guard.arm();
    tell(&bench.app);
    bench.fake.workers.settle();
    bench.fake.guard.disarm();
    assert_eq!(lines(&bench).len(), 1);
}

#[test]
fn a_turn_waits_for_the_other_thread_but_not_for_good() {
    let busy = AtomicBool::new(false);
    let mut first = Some(Turn::take(&busy, || panic!("nobody has it")));
    let second = Turn::take(&busy, || drop(first.take()));
    assert!(first.is_none() && busy.load(Ordering::Relaxed));
    let mut rests = 0;
    assert!(Turn::take(&busy, || rests += 1).is_none() && rests == RESTS);
    assert!(busy.load(Ordering::Relaxed), "the second has it still");
    drop(second);
    assert!(!busy.load(Ordering::Relaxed));
}

#[test]
fn a_panic_while_a_start_tells_waits_or_leaves_the_file_alone() {
    let sd = console("panics-held");
    panics("panics-held", || panic!("first"));
    let spy = SpyFs::new(sd.sd.clone());
    let (hit, pause) = spy.pause_on("create", &card::part_path(PANICS_FILE));
    let mut held = Some(pause.hold());
    let fake = Fake::new();
    fake.lanes_apart.store(true, Ordering::Relaxed);
    let bench = Bench::on_fake(spy, fake);
    tell(&bench.app);
    wait_until(|| hit.load(Ordering::Acquire), "the start to write the file");
    let before = sd.read_all(PANICS_FILE).unwrap();
    panics("panics-held", || panic!("too late"));
    assert!(sd.read_all(PANICS_FILE).unwrap() == before && BUSY.load(Ordering::Acquire), "written out of turn");
    REST.set(Box::new(move || {
        drop(held.take());
        wait_until(|| !BUSY.load(Ordering::Acquire), "the start to end its turn");
    }));
    panics("panics-held", || panic!("second"));
    bench.fake.workers.settle();
    let found = lines(&bench);
    assert!(found.len() == 1 && found[0].ends_with(": first"), "{found:?}");
    let found = told(&sd);
    assert!(found.len() == 1 && found[0].ends_with(": second"), "{found:?}");
}

#[test]
fn neither_the_card_nor_the_log_gets_a_path_from_a_message() {
    let sd = console("panics-private");
    panics("panics-private", || panic!("cannot read {}", "/roms/gba/My Game.gba"));
    let kept = String::from_utf8(sd.read_all(PANICS_FILE).unwrap()).unwrap();
    assert!(kept.contains("cannot read …") && !kept.contains("roms") && !kept.contains("Game"), "{kept}");
    let found = told(&sd);
    assert!(found[0].ends_with(": cannot read …"), "{found:?}");
}
