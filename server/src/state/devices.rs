//! The devices using the server, and what is known.

use std::cmp::Reverse;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::State;
use crate::bytes::{ShownIp, ip_text};
use crate::lock::LockExt;
use crate::period::DEVICE_QUIET;
use crate::state::Note;

/// What a device list shows of one heard lately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub address: IpAddr,
    /// Empty while unknown.
    pub name: String,
    pub received: u64,
    pub sent: u64,
}

/// A device heard from lately, and how its name stands.
#[derive(Debug)]
pub struct Device {
    address: IpAddr,
    /// Empty while unknown.
    name: String,
    /// Bytes it uploaded to this server.
    received: u64,
    /// Bytes this server sent it.
    sent: u64,
    last: Instant,
    /// Questions sent for the name.
    asks: u8,
    next_ask: Instant,
    /// The DNS servers were asked for the name.
    is_dns_asked: bool,
    /// Silent for long; kept only to remember its name.
    is_gone: bool,
}

impl Device {
    pub fn address(&self) -> IpAddr {
        self.address
    }

    /// Empty while unknown.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Bytes it uploaded to this server.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Bytes this server sent it.
    pub fn sent(&self) -> u64 {
        self.sent
    }

    /// How long it has been silent.
    pub fn idle(&self) -> Duration {
        self.last.elapsed()
    }

    fn is_heard_within(&self, quiet: Duration) -> bool {
        !self.is_gone && self.idle() <= quiet
    }

    /// Its name and address as a log line shows them.
    fn to_label(&self) -> String {
        if self.name.is_empty() { ip_text(self.address) } else { format!("{} {}", self.name, ShownIp(self.address)) }
    }

    /// Hears it again after it was gone.
    fn come_back(&mut self, now: Instant) {
        self.is_gone = false;
        (self.received, self.sent, self.last) = (0, 0, now);
        if self.name.is_empty() {
            (self.asks, self.next_ask, self.is_dns_asked) = (0, now, false);
        }
    }
}

/// Devices remembered after they left.
const GONE_KEPT: usize = 32;

#[derive(Default)]
pub(super) struct Roster(Mutex<Vec<Device>>);

/// Those here before those gone, each lately heard first.
fn latest_first(known: &mut [Device]) {
    known.sort_unstable_by_key(|device| (device.is_gone, Reverse(device.last)));
}

impl Roster {
    /// Notes `address`; its label when it is new or back.
    pub(super) fn seen(&self, address: IpAddr) -> Option<String> {
        let mut known = self.0.locked();
        let now = Instant::now();
        if let Some(device) = known.iter_mut().find(|device| device.address == address) {
            let was_gone = device.is_gone;
            if was_gone {
                device.come_back(now);
            } else {
                device.last = now;
            }
            return was_gone.then(|| device.to_label());
        }
        known.push(Device {
            address,
            name: String::new(),
            received: 0,
            sent: 0,
            last: now,
            asks: 0,
            next_ask: now,
            is_dns_asked: false,
            is_gone: false,
        });
        Some(ip_text(address))
    }

    /// Adds to the counts of `address`; data is activity.
    fn count(&self, address: IpAddr, received: u64, sent: u64) {
        let mut known = self.0.locked();
        if let Some(device) = known.iter_mut().find(|device| device.address == address) {
            device.received += received;
            device.sent += sent;
            device.last = Instant::now();
        }
    }

    pub(super) fn names_due(&self, now: Instant, gap: Duration, tries: u8) -> Vec<Ipv4Addr> {
        let due = |device: &&mut Device| {
            !device.is_gone && device.name.is_empty() && device.asks < tries && now >= device.next_ask
        };
        let mut known = self.0.locked();
        let asked = known.iter_mut().filter(due).filter_map(|device| {
            let IpAddr::V4(ip) = device.address else { return None };
            (device.asks, device.next_ask) = (device.asks + 1, now + gap);
            Some(ip)
        });
        asked.collect()
    }

    /// Devices nameless after their tries, counted as asked of DNS.
    pub(super) fn dns_names_due(&self, now: Instant, tries: u8) -> Vec<Ipv4Addr> {
        let due = |device: &&mut Device| {
            !device.is_gone
                && device.name.is_empty()
                && device.asks >= tries
                && !device.is_dns_asked
                && now >= device.next_ask
        };
        let mut known = self.0.locked();
        let asked = known.iter_mut().filter(due).filter_map(|device| {
            let IpAddr::V4(ip) = device.address else { return None };
            device.is_dns_asked = true;
            Some(ip)
        });
        asked.collect()
    }

    pub(super) fn name(&self, ip: Ipv4Addr, name: String) -> bool {
        let mut known = self.0.locked();
        let asked = known.iter_mut().find(|device| device.address == IpAddr::V4(ip) && device.asks > 0);
        asked.filter(|device| device.name.is_empty()).map(|device| device.name = name).is_some()
    }

    /// Each device heard within `quiet`, as listed; no sort.
    fn heard(&self, quiet: Duration) -> Vec<Heard> {
        let known = self.0.locked();
        let heard = known.iter().filter(|device| device.is_heard_within(quiet));
        heard
            .map(|device| Heard {
                address: device.address,
                name: device.name.clone(),
                received: device.received,
                sent: device.sent,
            })
            .collect()
    }

    /// The name `address` is known by, if any; no sort.
    fn name_of(&self, address: IpAddr) -> Option<String> {
        let known = self.0.locked();
        known
            .iter()
            .find(|device| device.address == address && !device.name.is_empty())
            .map(|device| device.name.clone())
    }

    /// Lends the devices heard within `quiet`, newest first.
    fn with_heard<R>(&self, quiet: Duration, visit: impl FnOnce(&[Device]) -> R) -> R {
        let mut known = self.0.locked();
        latest_first(&mut known);
        let heard = known.partition_point(|device| device.is_heard_within(quiet));
        visit(&known[..heard])
    }

    fn count_heard(&self, quiet: Duration) -> usize {
        self.0.locked().iter().filter(|device| device.is_heard_within(quiet)).count()
    }

    /// Marks the silent as gone, bounded; their labels.
    fn prune(&self, quiet: Duration) -> Vec<String> {
        let mut known = self.0.locked();
        let leaving = |device: &&mut Device| !device.is_gone && !device.is_heard_within(quiet);
        let left: Vec<String> = known
            .iter_mut()
            .filter(leaving)
            .map(|device| {
                device.is_gone = true;
                device.to_label()
            })
            .collect();
        let gone = known.iter().filter(|device| device.is_gone).count();
        if gone > GONE_KEPT {
            latest_first(&mut known);
            let keep = known.len() - (gone - GONE_KEPT);
            known.truncate(keep);
        }
        left
    }
}

impl State {
    /// Bytes received from every device.
    pub fn received_bytes(&self) -> u64 {
        self.received.get()
    }

    /// Bytes sent to every device.
    pub fn sent_bytes(&self) -> u64 {
        self.sent.get()
    }

    /// Notes a request from `address`; logs a new device.
    pub fn seen(&self, address: IpAddr) {
        if let Some(device) = self.devices.seen(address) {
            self.log(Note::device_connected(&device));
        }
    }

    /// IPv4 devices due a name question, counted as asked.
    pub fn names_due(&self, now: Instant, gap: Duration, tries: u8) -> Vec<Ipv4Addr> {
        self.devices.names_due(now, gap, tries)
    }

    /// IPv4 devices nameless after Bonjour, counted as asked of DNS.
    pub fn dns_names_due(&self, now: Instant, tries: u8) -> Vec<Ipv4Addr> {
        self.devices.dns_names_due(now, tries)
    }

    /// Keeps `name` for an asked device without one.
    pub fn name_device(&self, ip: Ipv4Addr, name: String) -> bool {
        self.devices.name(ip, name)
    }

    /// The devices heard from lately, unsorted.
    pub fn devices_heard(&self) -> Vec<Heard> {
        self.devices.heard(DEVICE_QUIET)
    }

    /// The name of the device at `address`, once known.
    pub fn device_name(&self, address: IpAddr) -> Option<String> {
        self.devices.name_of(address)
    }

    /// Devices heard from lately.
    pub fn device_count(&self) -> usize {
        self.devices.count_heard(DEVICE_QUIET)
    }

    /// Lends the devices heard from lately, the most recent first.
    pub fn with_devices<R>(&self, visit: impl FnOnce(&[Device]) -> R) -> R {
        self.devices.with_heard(DEVICE_QUIET, visit)
    }

    /// Marks devices silent for long as gone, logging each.
    pub fn prune_devices(&self) {
        self.prune_quieter_than(DEVICE_QUIET);
    }

    fn prune_quieter_than(&self, quiet: Duration) {
        for device in self.devices.prune(quiet) {
            self.log(Note::device_left(&device));
        }
    }

    /// Counts bytes that arrived from `peer`.
    pub fn received(&self, peer: Option<IpAddr>, n: u64) {
        self.received.add(n);
        peer.inspect(|address| self.devices.count(*address, n, 0));
    }

    /// Counts bytes that went to `peer`.
    pub fn sent(&self, peer: Option<IpAddr>, n: u64) {
        self.sent.add(n);
        peer.inspect(|address| self.devices.count(*address, 0, n));
    }
}

#[cfg(test)]
mod tests {
    use crate::config::Settings;

    use lang::Language;

    use super::*;

    /// Every line's English text.
    fn texts(state: &State) -> Vec<String> {
        state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect())
    }

    #[test]
    fn devices_come_and_go_with_a_log_line_each() {
        let state = State::new(Settings::default());
        let (first, second): (IpAddr, IpAddr) = ("192.168.1.20".parse().unwrap(), "192.168.1.31".parse().unwrap());
        state.seen(first);
        state.seen(second);
        state.seen(first);
        assert_eq!(
            state.with_devices(|list| list.iter().map(|device| device.address).collect::<Vec<_>>()),
            [first, second]
        );
        assert_eq!(state.device_count(), 2);
        let lines = texts(&state);
        assert_eq!(lines, ["Device 192.168.1.20 connected", "Device 192.168.1.31 connected"]);
        state.prune_devices();
        assert_eq!(texts(&state).len(), 2);
        state.prune_quieter_than(Duration::ZERO);
        assert!(state.with_devices(<[Device]>::is_empty) && state.device_count() == 0);
        let lines = texts(&state);
        assert!(lines.len() == 4 && lines[2..].iter().all(|line| line.ends_with(" disconnected")));
        state.seen(first);
        assert_eq!(texts(&state).last().unwrap(), "Device 192.168.1.20 connected");
    }

    /// Waits until the clock shows a later time.
    fn next_instant() {
        let now = Instant::now();
        while Instant::now() <= now {}
    }

    /// `address` heard, asked and named `name`.
    fn named(state: &State, address: IpAddr, name: &str) {
        state.seen(address);
        let IpAddr::V4(ip) = address else { panic!() };
        assert!(state.names_due(Instant::now(), Duration::ZERO, 1).contains(&ip));
        assert!(state.name_device(ip, name.into()));
    }

    #[test]
    fn a_named_device_is_named_as_it_connects_and_leaves() {
        let state = State::new(Settings::default());
        let (first, second): (IpAddr, IpAddr) = ("192.168.1.20".parse().unwrap(), "192.168.1.31".parse().unwrap());
        state.seen(second);
        named(&state, first, "Desk-Laptop");
        state.prune_quieter_than(Duration::ZERO);
        let lines = texts(&state);
        assert_eq!(lines[0], "Device 192.168.1.31 connected");
        assert_eq!(lines[1], "Device 192.168.1.20 connected");
        let left = &lines[2..];
        assert!(left.iter().any(|line| line == "Device Desk-Laptop 192.168.1.20 disconnected"), "{left:?}");
        assert!(left.iter().any(|line| line == "Device 192.168.1.31 disconnected"), "{left:?}");
    }

    #[test]
    fn a_device_that_comes_back_is_greeted_by_name() {
        let state = State::new(Settings::default());
        let address: IpAddr = "192.168.1.20".parse().unwrap();
        named(&state, address, "Desk-Laptop");
        state.prune_quieter_than(Duration::ZERO);
        state.seen(address);
        state.seen(address);
        assert_eq!(texts(&state).last().unwrap(), "Device Desk-Laptop 192.168.1.20 connected");
        assert_eq!(texts(&state).len(), 3);
        assert_eq!(state.device_count(), 1);
        assert_eq!(state.with_devices(|list| list[0].name().to_string()), "Desk-Laptop");
    }

    #[test]
    fn a_nameless_device_is_asked_again_when_it_comes_back() {
        let state = State::new(Settings::default());
        let ip = Ipv4Addr::new(192, 168, 1, 5);
        state.seen(ip.into());
        assert_eq!(state.names_due(Instant::now(), Duration::ZERO, 1), [ip]);
        state.prune_quieter_than(Duration::ZERO);
        assert!(state.names_due(Instant::now(), Duration::ZERO, 1).is_empty());
        state.seen(ip.into());
        assert_eq!(state.names_due(Instant::now(), Duration::ZERO, 1), [ip]);
    }

    #[test]
    fn gone_devices_are_neither_counted_nor_listed_nor_asked() {
        let state = State::new(Settings::default());
        let (first, second): (IpAddr, IpAddr) = ("192.168.1.20".parse().unwrap(), "192.168.1.31".parse().unwrap());
        state.seen(first);
        state.prune_quieter_than(Duration::ZERO);
        state.seen(second);
        assert_eq!(state.device_count(), 1);
        assert_eq!(state.with_devices(|list| list.iter().map(Device::address).collect::<Vec<_>>()), [second]);
        let due = state.names_due(Instant::now(), Duration::ZERO, 1);
        assert_eq!(due, [Ipv4Addr::new(192, 168, 1, 31)]);
        assert_eq!(state.dns_names_due(Instant::now() + Duration::from_secs(9), 0), due);
    }

    #[test]
    fn only_the_most_recently_gone_devices_are_remembered() {
        let roster = Roster::default();
        let address = |n: usize| IpAddr::V4(Ipv4Addr::new(192, 168, 1, n as u8));
        let total = GONE_KEPT + 8;
        for n in 0..total {
            roster.seen(address(n));
            next_instant();
        }
        assert_eq!(roster.prune(Duration::ZERO).len(), total);
        let kept: Vec<IpAddr> = roster.0.locked().iter().map(|device| device.address).collect();
        assert_eq!(kept.len(), GONE_KEPT);
        assert!(kept.contains(&address(total - 1)) && !kept.contains(&address(0)));
        assert!(roster.prune(Duration::ZERO).is_empty());
        assert_eq!(roster.seen(address(0)).as_deref(), Some("192.168.1.0"));
    }

    #[test]
    fn dns_is_asked_once_after_the_bonjour_tries() {
        let state = State::new(Settings::default());
        let ip = Ipv4Addr::new(192, 168, 1, 1);
        state.seen(ip.into());
        let (now, gap) = (Instant::now(), Duration::from_secs(1));
        assert!(state.dns_names_due(now, 2).is_empty());
        assert_eq!(state.names_due(now, gap, 2), [ip]);
        assert_eq!(state.names_due(now + gap, gap, 2), [ip]);
        assert!(state.dns_names_due(now + gap, 2).is_empty());
        assert_eq!(state.dns_names_due(now + gap * 2, 2), [ip]);
        assert!(state.dns_names_due(now + gap * 9, 2).is_empty());
        assert!(state.name_device(ip, "router".into()));
    }

    #[test]
    fn devices_keep_their_own_counts_beside_the_totals() {
        let state = State::new(Settings::default());
        let (first, second): (IpAddr, IpAddr) = ("192.168.1.20".parse().unwrap(), "192.168.1.31".parse().unwrap());
        state.seen(first);
        state.seen(second);
        state.received(Some(first), 700);
        state.received(Some(second), 5);
        state.received(Some(first), 300);
        state.sent(Some(second), 40);
        state.sent(None, 2);
        let count = |address| {
            let find = |list: &[Device]| {
                list.iter().find(|device| device.address == address).map(|device| (device.received, device.sent))
            };
            state.with_devices(find)
        };
        assert_eq!((count(first), count(second)), (Some((1000, 0)), Some((5, 40))));
        assert_eq!((state.received_bytes(), state.sent_bytes()), (1005, 42));
        // A long upload keeps its device active.
        let latest = || state.with_devices(|list| list[0].address);
        assert_eq!(latest(), second);
        next_instant();
        state.received(Some(first), 1);
        assert_eq!(latest(), first);
    }
}
