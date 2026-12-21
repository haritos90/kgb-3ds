//! What the log says as Wi-Fi goes, returns or changes.

use crate::state::Note;

/// Readings in a row that settle the signal.
const SIGNAL_READINGS: u8 = 5;
/// At this many bars or fewer the signal is low.
const LOW_BARS: u8 = 1;

/// A network as one reading shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    /// None when the console withheld it.
    pub name: Option<String>,
    /// Empty until the console has one.
    pub address: String,
}

impl Network {
    /// Another address, or another name where both are known.
    fn differs(&self, other: &Network) -> bool {
        let names = self.name.as_ref().zip(other.name.as_ref());
        self.address != other.address || names.is_some_and(|(mine, theirs)| mine != theirs)
    }
}

/// What one reading of Wi-Fi shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub is_up: bool,
    pub network: Network,
    /// Signal bars, 0 to 3.
    pub bars: u8,
}

/// Low and good readings in a row, and low told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signal {
    pub low: u8,
    pub good: u8,
    pub is_told: bool,
}

impl Signal {
    /// Losing Wi-Fi starts both counts again.
    fn next(self, is_up: bool, bars: u8) -> Signal {
        if !is_up {
            return Signal { low: 0, good: 0, ..self };
        }
        if bars <= LOW_BARS {
            let low = (self.low + 1).min(SIGNAL_READINGS);
            return Signal { low, good: 0, is_told: self.is_told || low == SIGNAL_READINGS };
        }
        let good = (self.good + 1).min(SIGNAL_READINGS);
        Signal { low: 0, good, is_told: self.is_told && good < SIGNAL_READINGS }
    }
}

/// `with` the name, or `without` if unnamed.
fn named(with: fn(&str) -> Note, without: fn() -> Note, network: Option<&Network>) -> Note {
    network.and_then(|network| network.name.as_deref()).map_or_else(without, with)
}

fn changed(network: &Network) -> Note {
    let name = network.name.as_ref().map_or_default(|name| format!("{name} "));
    Note::network_changed(&format!("{name}{}", network.address))
}

/// Wi-Fi after one reading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub is_up: bool,
    /// Up, but untold: it waits for an address.
    pub is_waiting: bool,
    /// The network last seen with an address while up.
    pub network: Option<Network>,
    pub signal: Signal,
}

impl Link {
    /// Up and already told.
    fn is_told(&self) -> bool {
        self.is_up && !self.is_waiting
    }

    /// A reading after `previous`, and the lines it logs.
    pub fn next(previous: Option<Link>, read: Reading) -> (Link, Vec<Note>) {
        let Reading { is_up, network: read_network, bars } = read;
        let was_told = previous.as_ref().is_some_and(Link::is_told);
        let was_low = previous.as_ref().is_some_and(|link| link.signal.is_told);
        let signal = previous.as_ref().map_or_default(|link| link.signal).next(is_up, bars);
        let known = previous.and_then(|link| link.network);
        // Down or without an address, the known network stays.
        let (present, before) = if !is_up || read_network.address.is_empty() {
            (Link { is_up, is_waiting: is_up && !was_told, network: known, signal }, None)
        } else {
            let same_address = known.as_ref().filter(|known| known.address == read_network.address);
            let name = read_network.name.or_else(|| same_address.and_then(|known| known.name.clone()));
            (Link { is_up, is_waiting: false, network: Some(Network { name, ..read_network }), signal }, known)
        };
        // Kept, the known network is also the one before.
        let before = before.as_ref().or(present.network.as_ref());
        let low = (present.signal.is_told && !was_low)
            .then(|| named(Note::wifi_signal_low, Note::wifi_signal_low_unnamed, present.network.as_ref()));
        let lines = link_line(before, was_told, &present).into_iter().chain(low).collect();
        (present, lines)
    }
}

/// Lost, connected, or changed, from `before` to `present`.
fn link_line(before: Option<&Network>, was_told: bool, present: &Link) -> Option<Note> {
    match (was_told, present.is_told()) {
        (true, false) if !present.is_up => Some(named(Note::wifi_lost, Note::wifi_lost_unnamed, before)),
        // Waiting for an address; told once it has one.
        (true | false, false) => None,
        (false, true) => {
            let now = present.network.as_ref()?;
            let is_elsewhere = before.is_some_and(|before| before.differs(now));
            Some(if is_elsewhere {
                changed(now)
            } else {
                named(Note::wifi_connected, Note::wifi_connected_unnamed, Some(now))
            })
        }
        (true, true) => {
            let now = present.network.as_ref()?;
            before.is_some_and(|before| before.differs(now)).then(|| changed(now))
        }
    }
}

#[cfg(test)]
mod tests {
    use lang::Language;

    use super::*;
    use crate::message::Kind;

    fn read(name: Option<&str>, address: &str) -> Network {
        Network { name: name.map(String::from), address: address.into() }
    }

    fn gone() -> Network {
        read(None, "")
    }

    fn home() -> Network {
        read(Some("Home"), "192.168.1.20")
    }

    /// Runs the readings at full signal and gathers the lines.
    fn logged(checks: &[(bool, Network)]) -> Vec<String> {
        let readings = checks.iter().map(|(is_up, network)| (*is_up, network.clone(), 3));
        logged_with_bars(&readings.collect::<Vec<_>>())
    }

    fn logged_with_bars(checks: &[(bool, Network, u8)]) -> Vec<String> {
        let mut link: Option<Link> = None;
        let mut found = Vec::new();
        for (is_up, network, bars) in checks {
            let (present, lines) =
                Link::next(link.take(), Reading { is_up: *is_up, network: network.clone(), bars: *bars });
            found.extend(lines.into_iter().map(|note| note.text(Language::DEFAULT.locale())));
            link = Some(present);
        }
        found
    }

    #[test]
    fn the_first_connection_is_told_once() {
        assert_eq!(logged(&[(true, home()), (true, home()), (true, home())]), ["WIFI Home connected"]);
        let late = [(false, gone()), (true, gone()), (true, gone()), (true, home()), (true, home())];
        assert_eq!(logged(&late), ["WIFI Home connected"]);
        assert_eq!(logged(&[(true, read(None, "192.168.1.7"))]), ["WIFI connected"]);
        assert!(logged(&[(false, gone()), (false, gone())]).is_empty());
    }

    #[test]
    fn loss_and_return_to_the_same_network_are_told_once() {
        let checks = [(true, home()), (false, gone()), (false, gone()), (true, gone()), (true, home()), (true, home())];
        assert_eq!(logged(&checks), ["WIFI Home connected", "WIFI Home lost", "WIFI Home connected"]);
        let unnamed = [(true, read(None, "192.168.1.7")), (false, gone())];
        assert_eq!(logged(&unnamed), ["WIFI connected", "WIFI lost"]);
        let flap = [(true, home()), (false, gone()), (true, gone()), (false, gone()), (true, home())];
        assert_eq!(logged(&flap), ["WIFI Home connected", "WIFI Home lost", "WIFI Home connected"]);
    }

    #[test]
    fn a_return_elsewhere_is_one_change() {
        let cafe = read(Some("Cafe"), "192.168.1.7");
        let checks = [(true, home()), (false, gone()), (true, cafe.clone()), (true, cafe)];
        assert_eq!(logged(&checks), ["WIFI Home connected", "WIFI Home lost", "WIFI changed to Cafe 192.168.1.7"]);
        let moved = [(true, home()), (false, gone()), (true, read(None, "192.168.1.21"))];
        assert_eq!(logged(&moved)[2], "WIFI changed to 192.168.1.21");
    }

    #[test]
    fn changes_while_up_are_told_once() {
        let cafe = read(Some("Cafe"), "192.168.1.7");
        let checks = [(true, home()), (true, gone()), (true, cafe.clone()), (true, cafe)];
        assert_eq!(logged(&checks), ["WIFI Home connected", "WIFI changed to Cafe 192.168.1.7"]);
        let renamed = [(true, home()), (true, read(Some("Home 5G"), "192.168.1.20"))];
        assert_eq!(logged(&renamed)[1], "WIFI changed to Home 5G 192.168.1.20");
        let silent = [(true, home()), (true, read(None, "192.168.1.20")), (true, home())];
        assert_eq!(logged(&silent), ["WIFI Home connected"]);
    }

    #[test]
    fn a_low_signal_is_told_after_five_checks_and_again_after_five_good() {
        let at = |bars: &[u8]| bars.iter().map(|bars| (true, home(), *bars)).collect::<Vec<_>>();
        let low = "WIFI Home signal low";
        assert_eq!(logged_with_bars(&at(&[1, 0, 1, 1, 1, 1, 0])), ["WIFI Home connected", low]);
        assert_eq!(logged_with_bars(&at(&[1, 1, 1, 1, 2, 1, 1, 1, 1])), ["WIFI Home connected"]);
        let back = at(&[1, 1, 1, 1, 1, 3, 3, 3, 3, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 0, 0, 0, 0, 0]);
        assert_eq!(logged_with_bars(&back), ["WIFI Home connected", low, low]);
        let mut lost = at(&[1, 1, 1, 1]);
        lost.push((false, gone(), 0));
        lost.extend(at(&[1, 1, 1, 1]));
        assert_eq!(logged_with_bars(&lost), ["WIFI Home connected", "WIFI Home lost", "WIFI Home connected"]);
        let unnamed: Vec<_> = (0..5).map(|_| (true, read(None, "192.168.1.7"), 0)).collect();
        assert_eq!(logged_with_bars(&unnamed), ["WIFI connected", "WIFI signal low"]);
    }

    #[test]
    fn losses_changes_and_a_weak_signal_warn() {
        let cafe = read(Some("Cafe"), "192.168.1.7");
        let mut link: Option<Link> = None;
        let mut levels = Vec::new();
        let checks =
            [(true, home(), 3), (false, gone(), 0), (true, cafe, 1), (true, read(Some("Cafe"), "192.168.1.7"), 1)];
        for (is_up, network, bars) in
            checks.into_iter().chain((0..5).map(|_| (true, read(Some("Cafe"), "192.168.1.7"), 0)))
        {
            let (present, lines) = Link::next(link.take(), Reading { is_up, network, bars });
            levels.extend(lines.into_iter().map(|note| note.kind()));
            link = Some(present);
        }
        assert_eq!(levels, [Kind::Info, Kind::Warning, Kind::Warning, Kind::Warning]);
    }
}
