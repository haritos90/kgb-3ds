//! Once a second: Wi-Fi, the console's readings, the server.

use std::time::Instant;

use server::net::backoff::Backoff;
use server::wifi::{Link, Network, Reading};

use super::Loop;
use crate::note::Note;
use crate::period::{CONNECT_AGAIN, CONNECT_MOST, next_poll};

/// Asks for Wi-Fi at once, then less and less often.
pub(super) const fn reconnect() -> Backoff {
    Backoff::new(CONNECT_AGAIN, CONNECT_MOST)
}

impl Loop {
    /// Applies a completed background status snapshot without blocking.
    pub(super) fn apply_status(&mut self, now: Instant) {
        let Some((stamp, snap)) = self.plat.take_status(self.status_stamp) else { return };
        let (had_wifi, had_ip) = (self.view.status.has_wifi, self.view.status.ip.clone());
        self.status_stamp = stamp;
        self.view.status.sample_network(self.app.plat.as_ref(), snap.has_wifi);
        self.view.status.name_network(snap.network.as_deref());
        if snap.has_power {
            self.view.status.apply_battery(&self.app.state, snap.battery);
        }
        self.note_wifi(snap.has_wifi, snap.network);
        if snap.has_wifi != had_wifi || self.view.status.ip != had_ip {
            self.follow(snap.has_wifi, now);
        }
    }

    pub(super) fn poll(&mut self, now: Instant) {
        self.apply_status(now);
        let wifi = self.view.status.has_wifi;
        let connect = self.wants_wifi_connect(wifi, now);
        self.plat.poll_status(connect, self.is_lit() || self.app.state.is_watched(), self.app.server.is_some());
        self.plat.watch_card();
        self.view.status.sample_network(self.app.plat.as_ref(), wifi);
        self.follow(wifi, now);
        self.view.status.sample_shown(&self.app, self.is_lit());
        // On the uptime's second, scheduled after poll work ends.
        self.next_poll = next_poll(self.app.state.started(), Instant::now());
    }

    /// The light's frame; the status worker sends a change.
    pub(super) fn follow_beacon(&mut self, is_pressed: bool, now: Instant) {
        if self.beacon.follow(&self.app, is_pressed, now) {
            // While it is busy, the next poll sends it.
            self.plat.poll_status(false, self.is_lit(), self.app.server.is_some());
        }
    }

    /// True when the background sampler should ask for Wi-Fi.
    fn wants_wifi_connect(&mut self, has_wifi: bool, now: Instant) -> bool {
        if has_wifi || !(self.app.should_serve || self.app.wants_network(now)) {
            self.reconnect.reset();
            false
        } else {
            !self.plat.is_status_busy() && self.status_stamp > 0 && self.reconnect.is_due(now)
        }
    }

    /// The server's side of a poll, run on presses too.
    pub(super) fn follow(&mut self, has_wifi: bool, now: Instant) {
        self.app.tick(has_wifi);
        self.app.tick_homebrew(has_wifi, now);
        self.app.tick_done(now);
        for note in self.plat.take_notes() {
            self.app.state.log(note);
        }
        self.proof.follow_debug(&self.app);
        if self.plat.take_relisten() && self.app.server.is_some() {
            self.app.restart(Note::SocketSizeChanged, now);
        }
        self.proof.judge(&self.app);
        self.nav.tick(&self.app, self.is_lit());
        self.view.status.follow(&self.app);
        self.nav.keep_code(&self.app, &self.view.status.url);
    }

    /// Logs Wi-Fi going, returning, changing or weak, once each.
    fn note_wifi(&mut self, is_up: bool, name: Option<String>) {
        let network = Network { name: is_up.then_some(name).flatten(), address: self.view.status.ip.clone() };
        let read = Reading { is_up, network, bars: self.view.status.wifi };
        let (present, lines) = Link::next(self.link.take(), read);
        lines.into_iter().for_each(|note| self.app.state.log(note));
        self.link = Some(present);
    }
}
