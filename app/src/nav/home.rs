//! The Home tab: the server, its address and devices.

use std::time::{Duration, Instant};

use server::failure::Failure;
use server::period::PIN_TURN;
use server::state;
use server::toast::Toast;
use ui::Label;
use ui::lang::capitalized;
use ui::model::controls::{EXIT, home};
use ui::model::{Bottom, Device, Home, HomeControls, Pair, PinClock, Serve, Tone, Top};
use ui::pace::Stamp;
use ui::screens;

use super::{Ask, Code, Control, Effect, Frame, Keys, link};
use crate::app::App;
use crate::language;
use crate::note::Note;
use crate::period::DEVICE_ACTIVE;

fn device(device: &state::Device) -> Device {
    Device {
        address: device.address().to_string(),
        name: device.name().to_string(),
        received: language::size(device.received()),
        sent: language::size(device.sent()),
        is_active: device.idle() < DEVICE_ACTIVE,
    }
}

/// What Home shows beyond every tab: uptime, traffic, devices.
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

pub fn input(frame: &Frame, keys: &Keys) -> Effect {
    if keys.is_pressed(home::SERVER) {
        // Stopping closes every connection: ask while devices transfer.
        let transfers =
            frame.app.state.with_transfers(|list| list.iter().filter(|transfer| transfer.peer().is_some()).count());
        if frame.app.should_serve && transfers > 0 {
            return Effect::Ask(Ask::StopServer { transfers });
        }
        return Effect::ToggleServer;
    }
    if keys.is_pressed(home::QR.key) {
        return match Code::open(frame.app, &frame.status.url, Instant::now()) {
            Ok(code) => Effect::Qr(code),
            Err(note) => {
                frame.app.state.log(note);
                Effect::None
            }
        };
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

pub fn controls(frame: &Frame) -> Vec<Control> {
    // Short here: the bottom screen's button names the server.
    let toggle = Control::bound(if frame.app.should_serve { &home::STOP } else { &home::START });
    let qr = frame.status.is_serving.then_some(Control::bound(&home::QR));
    let fixed = [Control::bound(&home::REMOTE), Control::bound(&home::SCREENS_OFF), Control::bound(&EXIT)];
    [toggle].into_iter().chain(qr).chain(fixed).collect()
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

/// The page PIN now; none while off or none drawn.
pub(super) fn page_pin(frame: &Frame) -> Option<state::ShownPin> {
    // A failing source logs itself and stops the server.
    frame.app.state.page_pin(Instant::now(), |bytes| frame.app.plat.secret(bytes)).ok().flatten()
}

/// The NAND PIN now; none while off or none drawn.
fn nand_pin(frame: &Frame) -> Option<state::ShownPin> {
    frame.app.state.nand_pin(Instant::now(), |bytes| frame.app.plat.secret(bytes)).ok().flatten()
}

/// The digits Home shows; unknown while none is drawn.
fn digits(is_on: bool, shown: Option<state::ShownPin>) -> Option<String> {
    is_on.then(|| shown.map_or_else(|| language::UNKNOWN.to_string(), |shown| shown.pin.to_string()))
}

/// The PIN's time left in whole seconds, rounded up.
pub(super) fn clock(left: Duration) -> PinClock {
    let whole = |time: Duration| u8::try_from(time.as_millis().div_ceil(1000)).unwrap_or(u8::MAX);
    PinClock { left: whole(left), period: whole(PIN_TURN) }
}

pub fn top(frame: &Frame) -> Top {
    let serve = serve(frame);
    let (shown, nand) = (page_pin(frame), nand_pin(frame));
    let (address, second) =
        match (frame.status.is_serving && !frame.status.url.is_empty(), &frame.status.host, frame.settings.has_mdns) {
            (false, _, _) => (language::string(Label::HomeNotServing), String::new()),
            (true, Some(h), _) => (h.clone(), frame.status.url.clone()),
            (true, None, true) => (frame.status.url.clone(), language::string(Label::HomeBonjourStarting)),
            (true, None, false) => (frame.status.url.clone(), language::string(Label::HomeBonjourOff)),
        };
    let home = Home {
        serve,
        note: capitalized(&frame.status.note.text()),
        address,
        second,
        pin: digits(frame.settings.is_pin_enabled, shown),
        nand_pin: digits(frame.settings.has_nand_access(), nand),
        clock: shown.map(|shown| clock(shown.left)),
        nand_clock: nand.map(|shown| clock(shown.left)),
        facts: vec![
            Pair::new(language::string(Label::FactUptime), screens::clock(frame.app.state.uptime().as_secs())),
            Pair::new(language::string(Label::HomeDevices), language::count(frame.app.state.device_count() as u64)),
            Pair::new(language::string(Label::FactReceived), language::size(frame.app.state.received_bytes())),
            Pair::new(language::string(Label::FactSent), language::size(frame.app.state.sent_bytes())),
            Pair::new(
                language::string(Label::FactSdFree),
                frame.status.sd.map_or(language::UNKNOWN.into(), |space| language::size(space.free)),
            ),
        ],
        log: frame.log.lines.clone(),
    };
    Top::Home(home)
}

pub fn bottom(frame: &Frame) -> Bottom {
    let settings = &frame.settings;
    let mut parts = vec![language::fill(
        Label::HomePort,
        &[&frame.app.server.as_ref().map_or(settings.port, server::net::Server::port).to_string()],
    )];
    if settings.has_web_page {
        parts.push(language::string(Label::HomeWebPage));
    }
    if settings.has_mdns {
        parts.push(language::string(Label::HomeBonjour));
    }
    Bottom::Home(HomeControls {
        is_serving: frame.status.is_serving,
        stops_server: frame.app.should_serve,
        is_online: frame.status.has_wifi,
        detail: if frame.status.is_serving {
            language::current().join(Label::DetailPair, &parts)
        } else {
            capitalized(&frame.status.note.text())
        },
        detail_tone: if serve(frame) == Serve::Waiting { Tone::Warn } else { Tone::Muted },
        model: frame.status.model.clone(),
        devices: frame.app.state.with_devices(|devices| devices.iter().map(device).collect()),
    })
}
