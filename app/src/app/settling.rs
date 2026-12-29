//! What closing waits for.

use super::App;

#[cfg(test)]
mod tests;

impl App {
    /// Whether work that closing waits for runs, requests aside.
    pub fn is_at_work(&self) -> bool {
        self.saver.take();
        self.emu_prefs.settle();
        self.core_updates.settle();
        self.reaping.take();
        self.state.is_writing()
            || !self.serving.is_free()
            || self.leaving.is_some()
            || !self.saver.is_free()
            || !self.emu_prefs.is_free()
            || !self.core_updates.is_free()
            || self.homebrew.is_writing()
            || self.stores_work.is_running()
            || !self.nand_open.is_free()
            || self.noted_jumps.is_settling()
            || !self.reaping.is_free()
    }

    /// Whether closing still waits for work or the server.
    pub fn is_settling(&mut self) -> bool {
        self.settle();
        // Requests first: one that ends may leave work.
        let is_busy = self.state.connections() > 0 || self.is_at_work();
        // Requests that just ended may have paused; none resumes now.
        self.state.abandon_idle_parts();
        self.reap_abandoned();
        is_busy || !self.reaping.is_free()
    }
}
