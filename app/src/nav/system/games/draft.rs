//! Delta-based draft for `Settings > Games` so concurrent `[games]` edits survive.

use server::emu::GlobalDefault;
use server::emu::prefs::{Prefs, SystemOverride};

use crate::app::App;

/// Tracks only user-edited `[general]` and `[systems]` fields during a session.
#[derive(Default)]
pub(super) struct PrefsDraft {
    live: Prefs,
    stamp: Option<u32>,
    global: Option<GlobalDefault>,
    systems: Vec<(&'static str, SystemOverride)>,
    merged: Prefs,
}

impl PrefsDraft {
    #[optimize(size)]
    pub fn begin(&mut self, saved: Prefs, stamp: u32) {
        self.live = saved;
        self.stamp = Some(stamp);
        self.global = None;
        self.systems.clear();
        self.merged = self.live.clone();
    }

    #[optimize(size)]
    pub fn sync(&mut self, app: &App) {
        let stamp = app.emu_prefs.stamp();
        if self.stamp == Some(stamp) {
            return;
        }
        self.live = app.emu_prefs.current();
        self.stamp = Some(stamp);
        self.rebuild();
    }

    #[optimize(size)]
    pub fn rebuild(&mut self) {
        let mut next = self.live.clone();
        if let Some(mode) = self.global {
            next.global = mode;
        }
        for (key, setting) in &self.systems {
            if *setting == SystemOverride::Auto {
                next.clear_system(key);
            } else {
                next.set_system(key, setting.clone());
            }
        }
        self.merged = next;
    }

    pub fn set_global(&mut self, mode: GlobalDefault) {
        self.global = (mode != self.live.global).then_some(mode);
        self.rebuild();
    }

    #[optimize(size)]
    pub fn set_system_key(&mut self, key: &'static str, setting: SystemOverride) {
        self.systems.retain(|(existing, _)| *existing != key);
        if setting != self.live.system(key) {
            self.systems.push((key, setting));
        }
    }

    pub fn shown(&self) -> &Prefs {
        &self.merged
    }

    pub fn has_changes(&self) -> bool {
        self.global.is_some() || !self.systems.is_empty()
    }

    pub fn discard(&mut self) {
        self.global = None;
        self.systems.clear();
        self.merged = self.live.clone();
    }

    pub fn take(&mut self) -> Option<(Option<GlobalDefault>, Vec<(&'static str, SystemOverride)>)> {
        let global = self.global.take();
        let systems = std::mem::take(&mut self.systems);
        (global.is_some() || !systems.is_empty()).then_some((global, systems))
    }
}
