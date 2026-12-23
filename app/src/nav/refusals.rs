//! What a refused press says on screen, from any thread.

use std::sync::{Arc, Mutex};

use server::failure::Fault;
use server::lock::LockExt;
use server::toast::Toast;

use super::confirm::Ask;
use super::files::prompts::Blocked;
use crate::language;
use crate::toast::Raised;

/// The newest of each, until the screens take it.
#[derive(Default)]
struct Said {
    toast: Option<Raised>,
    blocked: Option<Ask>,
}

/// Refusals waiting for the screens, shared with workers.
#[derive(Clone, Default)]
pub struct Refusals(Arc<Mutex<Said>>);

impl Refusals {
    /// Raises `toast` with `values` in its gaps.
    pub fn toast(&self, toast: Toast, values: &[&str]) {
        self.0.locked().toast = Some(Raised::new(toast, values));
    }

    /// Raises `toast`, its gap holding `fault`'s cause.
    pub fn because(&self, toast: Toast, fault: impl Into<Fault>) {
        self.toast(toast, &[&fault.into().cause(language::current())]);
    }

    /// Opens the blocked prompt: `why` `name` cannot be acted on.
    pub fn block(&self, name: &str, why: Blocked) {
        self.ask(Ask::Blocked { name: name.to_string(), why });
    }

    /// Opens `ask`, which holds a press back.
    pub(super) fn ask(&self, ask: Ask) {
        self.0.locked().blocked = Some(ask);
    }

    pub fn take_toast(&self) -> Option<Raised> {
        self.0.locked().toast.take()
    }

    pub(super) fn take_blocked(&self) -> Option<Ask> {
        self.0.locked().blocked.take()
    }
}

#[cfg(test)]
mod tests;
