//! Cancellation and progress callback hooks for wrapper installs.

use std::sync::atomic::{AtomicBool, Ordering};

use super::GameUpdateResult;

/// Cancellation predicate shared across read and write adapters.
pub type StopCheck<'a> = &'a (dyn Fn() -> bool + Sync);

/// Byte progress callback `(written, total)` for streaming wrapper installs.
pub type ProgressCheck<'a> = &'a (dyn Fn(u64, u64) + Sync);

/// Per-game callback fired as each batch wrapper finishes.
pub type GameProgressCheck<'a> = &'a (dyn Fn(&GameUpdateResult) + Sync);

/// Evaluates a cancellation callback via one shared call site.
#[inline(never)]
#[optimize(size)]
pub(crate) fn is_stopped(stop: &dyn Fn() -> bool) -> bool {
    stop()
}

/// Concrete cancellation handle shared across streaming verifiers.
#[derive(Clone, Copy)]
pub(crate) enum StopRef<'a> {
    Atomic(&'a AtomicBool),
    Fn(&'a dyn Fn() -> bool),
}

impl StopRef<'_> {
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn is_stopped(self) -> bool {
        match self {
            StopRef::Atomic(flag) => flag.load(Ordering::Acquire),
            StopRef::Fn(stop) => is_stopped(stop),
        }
    }
}

/// Direct cancellation and progress callbacks without dynamic dispatch.
pub(crate) trait WrapHooks: Sync {
    fn is_stopped(&self) -> bool;
    fn stop_ref(&self) -> StopRef<'_>;
    fn on_total(&self, _total: u64) {}
    fn on_advance(&self, _delta: u64, _written: u64, _total: u64) {}
}

/// Direct batch hooks avoiding dynamic dispatch on shipped paths.
pub(crate) trait BatchHooks: WrapHooks {
    fn on_game(&self, _result: &GameUpdateResult) {}
}

#[derive(Clone, Copy)]
pub(super) struct DynHooks<'a> {
    pub(super) stop: StopCheck<'a>,
    pub(super) progress: Option<ProgressCheck<'a>>,
}

impl WrapHooks for DynHooks<'_> {
    fn is_stopped(&self) -> bool {
        is_stopped(self.stop)
    }

    fn stop_ref(&self) -> StopRef<'_> {
        StopRef::Fn(self.stop)
    }

    fn on_total(&self, total: u64) {
        if let Some(on_progress) = self.progress {
            on_progress(0, total);
        }
    }

    fn on_advance(&self, _delta: u64, written: u64, total: u64) {
        if let Some(on_progress) = self.progress {
            on_progress(written, total);
        }
    }
}

impl BatchHooks for DynHooks<'_> {}

pub(super) struct DynBatchHooks<'a> {
    pub(super) stop: StopCheck<'a>,
    pub(super) on_game: Option<GameProgressCheck<'a>>,
}

impl WrapHooks for DynBatchHooks<'_> {
    fn is_stopped(&self) -> bool {
        is_stopped(self.stop)
    }

    fn stop_ref(&self) -> StopRef<'_> {
        StopRef::Fn(self.stop)
    }
}

impl BatchHooks for DynBatchHooks<'_> {
    fn on_game(&self, result: &GameUpdateResult) {
        if let Some(on_game) = self.on_game {
            on_game(result);
        }
    }
}
