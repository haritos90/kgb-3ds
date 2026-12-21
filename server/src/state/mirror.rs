//! Pictures for watching pages: last changes, pages, pace.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use super::State;
use crate::lock::{CondvarExt, LockExt};
use crate::mirror::{
    ConsoleOnly, Flags, Header, Marks, Picture, Readout, SCREEN_HEAD_BYTES, Slide, Withheld, write_screen,
};
use crate::period::{BUSY_PICTURE_PACE, PICTURE_PACE, PICTURES_KEPT, WATCHER_SILENCE};

/// Pages that may watch at once.
pub const MOST_WATCHERS: usize = 2;
/// Pictures kept for pages that lag, by count and bytes.
const RING_PICTURES: usize = 8;
const RING_BYTES: usize = 128 * 1024;

/// What the app's next picture must hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// What changed since its last picture.
    Changes,
    /// Every screen whole, for a page that has none.
    Whole,
}

/// A page's question: its id, and its newest picture.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub watcher: u32,
    pub since: u32,
    /// When it hears that nothing changed.
    pub until: Instant,
}

/// How a question ends.
pub enum Watch {
    Answer(Answer),
    /// Ended unanswered: timed out, superseded, or the worker is needed.
    Nothing,
    /// Two other pages watch.
    Full,
}

/// A screen's spans as kept; answers borrow them.
#[derive(Default)]
struct Spans {
    count: u32,
    bytes: Arc<[u8]>,
}

/// One picture kept for the pages.
struct Kept {
    number: u32,
    marks: Marks,
    slide: Slide,
    console_only: ConsoleOnly,
    readout: Readout,
    top: Spans,
    bottom: Spans,
}

impl Kept {
    fn of(number: u32, picture: &Picture<'_>) -> Kept {
        let spans = |coded: crate::mirror::Coded<'_>| Spans { count: coded.spans, bytes: Arc::from(coded.bytes) };
        let Picture { marks, slide, console_only, readout, .. } = *picture;
        Kept { number, marks, slide, console_only, readout, top: spans(picture.top), bottom: spans(picture.bottom) }
    }

    fn bytes(&self) -> usize {
        self.top.bytes.len() + self.bottom.bytes.len()
    }
}

fn top_of(kept: &Kept) -> &Spans {
    &kept.top
}

fn bottom_of(kept: &Kept) -> &Spans {
    &kept.bottom
}

#[derive(Clone, Copy)]
struct Watcher {
    id: u32,
    heard: Instant,
    /// Its newest question; older ones end.
    question: u32,
    /// An answer to it is on its way.
    is_sending: bool,
    /// When it last got a keyframe.
    keyframed: Option<Instant>,
}

/// Where an answer to a question starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    /// The page holds the newest picture.
    Waits,
    /// The keyframe, then every kept change.
    Keyframe,
    /// The kept changes from this place on.
    Ring(usize),
    /// Nothing leads on from the page's picture: a keyframe.
    Lacks,
}

#[derive(Default)]
struct Store {
    /// The newest picture's number; zero before the first.
    newest: u32,
    /// The newest whole picture, while the ring follows it.
    keyframe: Option<Kept>,
    /// The pictures after it, numbered one after another.
    ring: VecDeque<Kept>,
    ring_bytes: usize,
    wants_keyframe: bool,
    watchers: [Option<Watcher>; MOST_WATCHERS],
    /// When a page was last heard.
    heard: Option<Instant>,
    /// When the app last made a picture.
    pictured: Option<Instant>,
    budget: Budget,
    /// Moves with the access number; older pictures are dropped.
    pin_era: u32,
    /// Answers on their way, at most one per watcher slot.
    sending: usize,
}

impl Store {
    fn watchers(&self) -> usize {
        self.watchers.iter().flatten().count()
    }

    fn is_kept(&self, now: Instant) -> bool {
        self.heard.is_some_and(|heard| now.saturating_duration_since(heard) < PICTURES_KEPT)
    }

    /// Drops silent pages and, once none came lately, every picture.
    fn tidy(&mut self, now: Instant) {
        let is_silent = |watcher: &Watcher| now.saturating_duration_since(watcher.heard) >= WATCHER_SILENCE;
        for slot in &mut self.watchers {
            *slot = slot.filter(|watcher| !is_silent(watcher));
        }
        if !self.is_kept(now) {
            self.empty();
        }
        self.budget.tidy(now);
    }

    /// Lets pictures and pages go; numbers, answers, budget stay.
    fn empty(&mut self) {
        let (newest, budget, pin_era, sending) = (self.newest, self.budget.left(), self.pin_era, self.sending);
        *self = Store { newest, budget, pin_era, sending, ..Store::default() };
    }

    fn watcher(&mut self, id: u32) -> Option<&mut Watcher> {
        self.watchers.iter_mut().flatten().find(|watcher| watcher.id == id)
    }

    /// Page `id` asks: whether it watched already; none when full.
    fn hear(&mut self, id: u32, now: Instant) -> Option<bool> {
        let known = self.watcher(id);
        let is_known = known.is_some();
        let new = Watcher { id, heard: now, question: 0, is_sending: false, keyframed: None };
        match known {
            Some(watcher) => (watcher.heard, watcher.question) = (now, watcher.question.wrapping_add(1)),
            None => *self.watchers.iter_mut().find(|slot| slot.is_none())? = Some(new),
        }
        self.heard = Some(now);
        Some(is_known)
    }

    /// Page `id`'s question `question`, while no newer one came.
    fn asking(&mut self, id: u32, question: u32) -> Option<Watcher> {
        self.watcher(id).copied().filter(|watcher| watcher.question == question)
    }

    /// Whether `watcher` may have an answer now.
    fn may_answer(&self, watcher: Watcher) -> bool {
        !watcher.is_sending && self.sending < MOST_WATCHERS
    }

    /// `plan`'s answer leaves for page `id`.
    fn answered(&mut self, id: u32, plan: Plan, now: Instant) {
        self.sending += 1;
        if let Some(watcher) = self.watcher(id) {
            (watcher.heard, watcher.is_sending) = (now, true);
            watcher.keyframed = if plan == Plan::Keyframe { Some(now) } else { watcher.keyframed };
        }
    }

    fn plan(&self, since: u32, is_known: bool) -> Plan {
        let is_current = is_known && since != 0 && since <= self.newest;
        if is_current && since == self.newest {
            return Plan::Waits;
        }
        let first = self.ring.front().map(|kept| kept.number);
        let is_after_keyframe = self.keyframe.as_ref().is_none_or(|keyframe| since >= keyframe.number);
        if is_current
            && is_after_keyframe
            && let Some(first) = first.filter(|first| *first <= since + 1)
        {
            return Plan::Ring((since + 1 - first) as usize);
        }
        if self.keyframe.is_some() { Plan::Keyframe } else { Plan::Lacks }
    }

    /// The pictures `plan` sends, oldest first.
    fn pictures(&self, plan: Plan) -> impl Iterator<Item = &Kept> + Clone {
        let (keyframe, start) = match plan {
            Plan::Keyframe => (self.keyframe.as_ref(), 0),
            Plan::Ring(start) => (None, start),
            Plan::Waits | Plan::Lacks => (None, self.ring.len()),
        };
        keyframe.into_iter().chain(self.ring.range(start.min(self.ring.len())..))
    }

    fn header(&self, plan: Plan, is_busy: bool, is_debug: bool) -> Option<Header> {
        let newest = self.pictures(plan).last()?;
        let slides = self.pictures(plan).map(|kept| kept.slide).filter(|slide| *slide != Slide::None);
        let slide = if plan == Plan::Keyframe { Slide::None } else { slides.last().unwrap_or_default() };
        Some(Header {
            flags: Flags { marks: newest.marks, is_keyframe: plan == Plan::Keyframe, is_slowed: is_busy },
            slide,
            watchers: self.watchers() as u8,
            number: newest.number,
            console_only: newest.console_only,
            readout: is_debug.then_some(newest.readout),
        })
    }

    /// One screen's spans across `plan`; none while it is withheld.
    fn screen(&self, plan: Plan, is_withheld: bool, side: fn(&Kept) -> &Spans) -> impl Iterator<Item = &Spans> + Clone {
        self.pictures(plan).filter(move |_| !is_withheld).map(side)
    }

    /// The answer `plan` gives, when the budget lets it go.
    fn answer(&mut self, plan: Plan, is_busy: bool, is_debug: bool, now: Instant) -> Option<Parts> {
        let header = self.header(plan, is_busy, is_debug)?;
        let Withheld { top, bottom } = header.flags.marks.withheld;
        let (top, bottom) = (self.screen(plan, top, top_of), self.screen(plan, bottom, bottom_of));
        let bytes = |spans: &Spans| spans.bytes.len();
        let size = header.size() + 2 * SCREEN_HEAD_BYTES + top.clone().map(bytes).sum::<usize>();
        let size = size + bottom.clone().map(bytes).sum::<usize>();
        if !self.budget.fits(size, is_busy) {
            return None;
        }
        let (mut head, mut parts) = (Vec::with_capacity(header.size() + SCREEN_HEAD_BYTES), Vec::new());
        header.write(&mut head);
        for screen in [top, bottom] {
            let count: u32 = screen.clone().map(|spans| spans.count).sum();
            write_screen(&mut head, count, []);
            parts.push(Arc::from(std::mem::take(&mut head)));
            // The store's own bytes, shared rather than copied.
            parts.extend(screen.filter(|spans| !spans.bytes.is_empty()).map(|spans| Arc::clone(&spans.bytes)));
        }
        self.budget.spend(size, now);
        Some(parts)
    }

    fn due(&self, now: Instant, is_busy: bool) -> Option<Due> {
        let pace = if is_busy { BUSY_PICTURE_PACE } else { PICTURE_PACE };
        let is_paced = self.pictured.is_some_and(|at| now.saturating_duration_since(at) < pace);
        if self.watchers() == 0 || is_paced || !self.budget.fits(0, is_busy) {
            return None;
        }
        Some(if self.wants_keyframe { Due::Whole } else { Due::Changes })
    }

    fn keep(&mut self, picture: &Picture<'_>, now: Instant) -> u32 {
        self.newest = self.newest.saturating_add(1);
        self.pictured = Some(now);
        let kept = Kept::of(self.newest, picture);
        if picture.is_whole {
            self.ring.clear();
            self.ring_bytes = 0;
            self.keyframe = Some(kept);
            self.wants_keyframe = false;
            return self.newest;
        }
        self.ring_bytes += kept.bytes();
        self.ring.push_back(kept);
        while self.ring.len() > RING_PICTURES || (self.ring_bytes > RING_BYTES && self.ring.len() > 1) {
            let dropped = self.ring.pop_front().map_or(0, |kept| kept.bytes());
            self.ring_bytes -= dropped;
            // The keyframe no longer leads on to the ring.
            self.keyframe = None;
        }
        self.newest
    }

    /// Bytes held for pictures, beside the store itself.
    fn held(&self) -> usize {
        let pictures: usize = self.keyframe.iter().chain(&self.ring).map(Kept::bytes).sum();
        pictures + self.ring.capacity() * size_of::<Kept>() + self.budget.held()
    }
}

/// The store behind its lock; what the app reads without.
#[derive(Default)]
pub(super) struct Mirror {
    store: Mutex<Store>,
    /// Wakes the waiting questions on each picture.
    fresh: Condvar,
    is_watched: AtomicBool,
    is_kept: AtomicBool,
    pin_era: AtomicU32,
}

impl Mirror {
    fn note(&self, store: &Store, now: Instant) {
        self.is_watched.store(store.watchers() > 0, Ordering::Relaxed);
        self.is_kept.store(store.is_kept(now), Ordering::Relaxed);
    }
}

impl State {
    /// Whether a page watches, so the app makes pictures.
    pub fn is_watched(&self) -> bool {
        self.mirror.is_watched.load(Ordering::Relaxed)
    }

    /// Whether a page watched lately, so pictures' memory stays.
    pub fn keeps_pictures(&self) -> bool {
        self.mirror.is_kept.load(Ordering::Relaxed)
    }

    /// Whether a transfer runs, so answers come slowed.
    pub fn is_transferring(&self) -> bool {
        !self.transfers.locked().is_empty()
    }

    /// The picture the app should make now, if any.
    pub fn picture_due(&self, now: Instant) -> Option<Due> {
        let is_busy = self.is_transferring();
        let mut store = self.mirror.store.locked();
        store.tidy(now);
        self.mirror.note(&store, now);
        store.due(now, is_busy)
    }

    /// Moves with the access number; older canvases are redrawn.
    pub fn pin_era(&self) -> u32 {
        self.mirror.pin_era.load(Ordering::Relaxed)
    }

    /// Drops every picture made under the access number before.
    pub(super) fn follow_access(&self) {
        let mut store = self.mirror.store.locked();
        store.pin_era = store.pin_era.wrapping_add(1);
        (store.keyframe, store.ring, store.ring_bytes) = (None, VecDeque::new(), 0);
        self.mirror.pin_era.store(store.pin_era, Ordering::Relaxed);
    }

    /// Keeps the app's picture and wakes the waiting questions.
    pub fn publish(&self, picture: &Picture<'_>, now: Instant) -> u32 {
        let mut store = self.mirror.store.locked();
        // Drawn before the access number moved: the app draws again.
        if picture.pin_era != store.pin_era {
            return store.newest;
        }
        let number = store.keep(picture, now);
        drop(store);
        self.mirror.fresh.notify_all();
        number
    }

    /// Drops silent pages and, once none asks, every picture.
    pub fn tidy_pictures(&self, now: Instant) {
        let mut store = self.mirror.store.locked();
        store.tidy(now);
        self.mirror.note(&store, now);
    }

    /// Bytes held for pictures.
    pub fn picture_bytes(&self) -> usize {
        self.mirror.store.locked().held()
    }

    /// Whether page `id` watches now, so it may press.
    pub(super) fn is_watching(&self, id: u32) -> bool {
        let mut store = self.mirror.store.locked();
        store.tidy(Instant::now());
        store.watcher(id).is_some()
    }

    /// Page `id` stopped watching; the last to go frees everything.
    pub fn leave(&self, id: u32) {
        self.release_presses(id);
        let mut store = self.mirror.store.locked();
        let leaving = store.watchers.iter_mut().find(|slot| slot.is_some_and(|watcher| watcher.id == id));
        let Some(slot) = leaving else { return };
        *slot = None;
        if store.watchers() == 0 {
            store.empty();
        }
        self.mirror.note(&store, Instant::now());
        drop(store);
        // Its waiting question ends.
        self.mirror.fresh.notify_all();
    }

    /// Wakes the waiting questions, to look at `give_up` again.
    pub fn wake_watchers(&self) {
        // Taken, so no question is between its look and wait.
        drop(self.mirror.store.locked());
        self.mirror.fresh.notify_all();
    }

    /// Waits until a picture newer than the page's can go.
    pub fn watch(self: &Arc<Self>, ask: Ask, give_up: &dyn Fn() -> bool) -> Watch {
        let is_debug = self.settings().is_debug;
        let mut store = self.mirror.store.locked();
        let now = Instant::now();
        store.tidy(now);
        let heard = store.hear(ask.watcher, now);
        self.mirror.note(&store, now);
        let (Some(is_known), Some(watcher)) = (heard, store.watcher(ask.watcher).copied()) else { return Watch::Full };
        // The page's older question ends.
        self.mirror.fresh.notify_all();
        loop {
            let (now, is_busy) = (Instant::now(), self.is_transferring());
            store.tidy(now);
            let Some(asking) = store.asking(ask.watcher, watcher.question) else { return Watch::Nothing };
            let plan = store.plan(ask.since, is_known);
            store.wants_keyframe |= plan == Plan::Lacks;
            // At most one keyframe a pace for each page.
            let keyframes = asking.keyframed.filter(|_| plan == Plan::Keyframe).map(|at| at + PICTURE_PACE);
            let paced = keyframes.filter(|until| now < *until);
            let answer = match plan {
                Plan::Keyframe | Plan::Ring(_) if paced.is_none() && store.may_answer(asking) => {
                    store.answer(plan, is_busy, is_debug, now)
                }
                Plan::Keyframe | Plan::Ring(_) | Plan::Waits | Plan::Lacks => None,
            };
            if let Some(bytes) = answer {
                store.answered(ask.watcher, plan, now);
                return Watch::Answer(Answer::new(bytes, self, ask.watcher));
            }
            if now >= ask.until || give_up() {
                return Watch::Nothing;
            }
            let is_held = matches!(plan, Plan::Keyframe | Plan::Ring(_));
            let budget = store.budget.moves().filter(|_| is_held);
            let wake = [budget, paced].into_iter().flatten().fold(ask.until, Instant::min);
            store = self.mirror.fresh.wait_timeout_locked(store, wake.saturating_duration_since(now));
        }
    }
}

mod answer;
mod budget;
#[cfg(test)]
mod tests;

pub use answer::Answer;
use answer::Parts;
use budget::Budget;
