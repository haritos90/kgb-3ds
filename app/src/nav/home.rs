//! The first tab: the server above, its jobs below.

#[cfg(test)]
mod tests;

use std::io;
use std::time::{Duration, Instant};

use server::failure::Failure;
use server::period::PIN_TURN;
use server::state;
use server::toast::Toast;
use ui::Label;
use ui::lang::capitalized;
use ui::model::controls::{EXIT, home};
use ui::model::{Bottom, Device, Home, HomeControls, Pair, PinClock, Plaque, Serve, Top};
use ui::pace::Stamp;
use ui::screens;

use super::jobs::options;
use super::jobs::speed::Speed;
use super::when_done::Plan;
use super::{Ask, Code, Control, Effect, Frame, Keys, jobs, link};
use crate::app::App;
use crate::language;
use crate::note::Note;
use crate::period::DEVICE_ACTIVE;

pub struct State {
    pub(super) jobs: jobs::State,
    speed: Speed,
}

impl State {
    pub fn new() -> State {
        State { jobs: jobs::State::new(), speed: Speed::new() }
    }

    /// Once a second: the speed of every job together.
    pub fn sample(&mut self, app: &App) {
        self.speed.sample(&app.state, Instant::now());
    }

    pub fn enter(&mut self) {
        self.jobs.enter();
    }

    /// Drops stale activity motion while keeping cursor and scroll.
    pub fn reset_motion(&mut self) {
        self.jobs.reset_motion();
    }

    /// Whether the Options take the keys.
    pub fn has_options(&self) -> bool {
        self.jobs.has_options()
    }

    /// Next Activity motion deadline; none when at rest.
    pub fn until(&self) -> Option<Instant> {
        self.jobs.until()
    }

    /// The jobs' keys, then the server's; Options take all.
    pub fn input(&mut self, frame: &Frame, keys: &Keys, is_guarded: bool) -> Effect {
        let had_options = self.has_options();
        let effect = self.jobs.input(frame, keys, is_guarded);
        if had_options || self.has_options() || !matches!(effect, Effect::None) {
            return effect;
        }
        // B may be meant for what has just closed.
        if is_guarded && keys.is_pressed(home::SERVER) {
            return Effect::None;
        }
        server_input(frame, keys)
    }

    /// Brings the list up to date.
    pub fn prepare(&mut self, frame: &Frame) -> Option<Ask> {
        self.jobs.prepare(frame)
    }

    pub fn controls(&self, frame: &Frame, plan: &Plan) -> Vec<Control> {
        if let Some(choosing) = plan.controls() {
            return choosing.to_vec();
        }
        if self.has_options() {
            return options::CONTROLS.to_vec();
        }
        let toggle = Control::bound(if frame.app.should_serve { &home::STOP } else { &home::START });
        let options = self.jobs.can_open(frame.app).then_some(Control::bound(&home::OPTIONS));
        let fixed = [&home::REMOTE, &home::QR, &home::SCREENS_OFF, &EXIT].map(Control::bound);
        [toggle].into_iter().chain(options).chain(fixed).collect()
    }

    pub fn bottom(&self, frame: &Frame, plan: &Plan) -> Bottom {
        if let Some(options) = self.jobs.options_bottom(frame.app, plan) {
            return options;
        }
        Bottom::Home(HomeControls {
            stops_server: frame.app.should_serve,
            is_online: frame.status.has_wifi,
            is_serving: frame.status.is_serving,
            jobs: self.jobs.list(),
            has_options: self.jobs.can_open(frame.app),
            when_done: plan.control(self.jobs.is_busy(), frame.app.restart_waits()),
            summary: self.jobs.summary(),
            picker: plan.picker(),
        })
    }

    /// Outlined: inside its caller it would be built for speed.
    #[inline(never)]
    pub fn top(&self, frame: &Frame) -> Top {
        let (shown, nand) = (page_pin(frame), nand_pin(frame));
        let (address, second) = addresses(frame);
        Top::Home(Box::new(Home {
            serve: serve(frame),
            note: capitalized(&frame.status.note.text()),
            address,
            second,
            pin: digits(frame.settings.is_pin_enabled, shown),
            nand_pin: digits(frame.settings.has_nand_access(), nand),
            clock: shown.map(|shown| clock(shown.left)),
            nand_clock: nand.map(|shown| clock(shown.left)),
            facts: facts(frame),
            devices: devices(&frame.app.state),
            speed: self.speed.shown(&frame.app.state, frame.rates),
            values: values(frame),
        }))
    }
}

/// What the tab shows beyond every tab: uptime, traffic, devices.
pub fn stamp(app: &App, shown: Stamp) -> Stamp {
    let state = &app.state;
    let devices = state.with_devices(|devices| {
        devices.iter().fold(shown, |stamp, device| {
            let stamp = stamp.with_hashed(&device.address()).with_hashed(device.name());
            stamp.with_size(device.received()).with_size(device.sent()).with_flag(device.idle() < DEVICE_ACTIVE)
        })
    });
    let traffic = devices.with_size(state.received_bytes()).with_size(state.sent_bytes());
    // A NAND PIN used changes before its window ends.
    let pins = traffic.with(state.used_nand_pins() as u64);
    pins.with(state.uptime().as_secs()).with(state.device_count() as u64)
}

/// Opens the QR code, or says why there is none.
fn open_code(frame: &Frame) -> Effect {
    match Code::open(frame.app, &frame.status.url, Instant::now()) {
        Ok(code) => Effect::Qr(code),
        Err(note) => {
            frame.app.state.log(note);
            frame.app.refusals.toast(Toast::NotOpened, &[&frame.status.note.text()]);
            Effect::None
        }
    }
}

/// Transfers over a connection, which stopping the server closes.
pub(super) fn connected(app: &App) -> usize {
    app.state.with_transfers(|list| list.iter().filter(|transfer| transfer.peer().is_some()).count())
}

fn server_input(frame: &Frame, keys: &Keys) -> Effect {
    if keys.is_pressed(home::SERVER) {
        if !frame.app.should_serve {
            return Effect::ToggleServer;
        }
        return Effect::Ask(Ask::StopServer { transfers: connected(frame.app) });
    }
    if keys.is_pressed(home::QR.key) {
        return open_code(frame);
    }
    if keys.is_pressed(home::REMOTE.key) {
        if !frame.status.has_wifi {
            frame.app.refusals.because(Toast::NotStarted, Failure::NoWifi);
            return Effect::None;
        }
        return link::open(frame.app);
    }
    Effect::None
}

/// On, off, or waiting for Wi-Fi.
fn serve(frame: &Frame) -> Serve {
    if frame.status.is_serving {
        Serve::On
    } else if frame.status.note == Note::WaitingForWifi {
        Serve::Waiting
    } else {
        Serve::Off
    }
}

/// The console's random bytes, for both PINs.
fn random<'a>(frame: &'a Frame) -> impl FnMut(&mut [u8]) -> io::Result<()> + 'a {
    |bytes| frame.app.plat.secret(bytes)
}

/// The page PIN now; none while off or none drawn.
pub(super) fn page_pin(frame: &Frame) -> Option<state::ShownPin> {
    // A failing source logs itself and stops the server.
    frame.app.state.page_pin(frame.now, random(frame)).ok().flatten()
}

/// The NAND PIN now; none while off or none drawn.
fn nand_pin(frame: &Frame) -> Option<state::ShownPin> {
    frame.app.state.nand_pin(frame.now, random(frame)).ok().flatten()
}

/// The digits shown; unknown while none is drawn.
fn digits(is_on: bool, shown: Option<state::ShownPin>) -> Option<String> {
    is_on.then(|| shown.map_or_else(|| language::UNKNOWN.to_string(), |shown| shown.pin.to_string()))
}

/// Seconds of `time`, a part of one counted whole.
fn whole_seconds(time: Duration) -> u64 {
    time.as_secs() + u64::from(time.subsec_nanos() > 0)
}

/// The PIN's time left in whole seconds.
pub(super) fn clock(left: Duration) -> PinClock {
    let short = |time: Duration| u8::try_from(whole_seconds(time)).unwrap_or(u8::MAX);
    PinClock { left: short(left), period: short(PIN_TURN) }
}

/// The address to type, then what stands beside the state.
fn addresses(frame: &Frame) -> (String, String) {
    let url = &frame.status.url;
    if !frame.status.is_serving || url.is_empty() {
        return (language::string(Label::HomeNotServing), String::new());
    }
    match &frame.status.host {
        Some(host) => (host.clone(), url.clone()),
        None if frame.settings.has_mdns => (url.clone(), language::string(Label::HomeBonjourStarting)),
        None => (url.clone(), language::string(Label::HomeBonjourOff)),
    }
}

fn facts(frame: &Frame) -> Vec<Pair> {
    let state = &frame.app.state;
    let free = |space: Option<server::platform::Space>| {
        space.map_or_else(|| language::UNKNOWN.to_string(), |space| language::size(space.free))
    };
    vec![
        Pair::new(language::string(Label::HomeReceived), language::size(state.received_bytes())),
        Pair::new(language::string(Label::FactSent), language::size(state.sent_bytes())),
        Pair::new(language::string(Label::FactSdFree), free(frame.status.sd)),
        Pair::new(language::string(Label::FactNandFree), free(frame.status.nand)),
        Pair::new(language::string(Label::FactUptime), screens::clock(state.uptime().as_secs())),
    ]
}

fn device(device: &state::Device) -> Device {
    let name = device.name();
    Device {
        name: if name.is_empty() { server::bytes::ip_text(device.address()) } else { name.to_string() },
        is_named: !name.is_empty(),
        received: language::size(device.received()),
        sent: language::size(device.sent()),
        is_active: device.idle() < DEVICE_ACTIVE,
    }
}

/// Those in use in fixed order, then the last heard.
fn devices(state: &state::State) -> Vec<Device> {
    state.with_devices(|heard| {
        let mut listed: Vec<&state::Device> = Vec::with_capacity(heard.len());
        let mut active = 0;
        for device in heard {
            let mut at = listed.len();
            if device.idle() < DEVICE_ACTIVE {
                at = listed[..active].partition_point(|other| other.address() < device.address());
                active += 1;
            }
            listed.insert(at, device);
        }
        listed.into_iter().map(device).collect()
    })
}

/// Time until the LCDs go dark, network, port, then warnings.
fn values(frame: &Frame) -> Vec<Plaque> {
    let plaque =
        |label: Label, value: String| Plaque { fact: Pair::new(language::string(label), value), is_warning: false };
    let warning = |label: Label, value: String| Plaque { is_warning: true, ..plaque(label, value) };
    let status = frame.status;
    let dark = match frame.dark_in {
        Some(Duration::ZERO) => language::string(Label::HomeDarkNow),
        // Rounded up, so that it ends as they go dark.
        Some(left) => screens::clock(whole_seconds(left)),
        None => language::string(Label::SettingNever),
    };
    let dark = plaque(home::SCREENS_OFF.label, dark);
    let network = match &status.network {
        _ if !status.has_wifi => warning(Label::GaugeWifi, language::string(Label::HomeNotConnected)),
        Some(name) => plaque(Label::GaugeWifi, name.clone()),
        None => plaque(Label::GaugeWifi, language::UNKNOWN.to_string()),
    };
    let port = frame.app.server.as_ref().map_or(frame.settings.port, server::net::Server::port).to_string();
    let mut parts = vec![port];
    if frame.settings.has_mdns {
        parts.push(language::string(Label::HomeBonjour));
    }
    let port = plaque(Label::HomePortFact, language::current().join(Label::DetailPair, &parts));
    let mut values = vec![dark, network, port];
    if !frame.settings.has_web_page {
        values.push(plaque(Label::HomeWebPage, language::string(Label::ValueOff)));
    }
    if let Some((count, address)) = frame.app.state.refused_sign_ins() {
        let from = [language::count(u64::from(count)), server::bytes::ip_text(address)];
        values.push(warning(
            Label::HomeRefused,
            language::fill(Label::HomeRefusedFrom, &from.each_ref().map(String::as_str)),
        ));
    }
    values
}
