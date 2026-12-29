//! The System menu: its rows, their actions, the console gauges.

use server::platform::Power;
use ui::Label;
use ui::model::{Bottom, Gauge, Key, Menu, MenuRow, Opens, Panel, Place, Tone, Top};
use ui::screens::{self, MENU_WINDOW};

use super::settings::SETTINGS_HEADINGS;
use super::{Page, State};
use crate::language;
use crate::meter::{self, Core, Meter};
use crate::nav::{Ask, Control, Effect, Frame, Keys};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Updates,
    Settings,
    Log,
    Notes,
    Pending,
    Tickets,
    Mods,
    Limits,
    Reboot,
    Off,
    Debug,
}

/// Every menu row: Updates first, debug last.
const ITEMS: [Item; 11] = [
    Item::Updates,
    Item::Settings,
    Item::Log,
    Item::Notes,
    Item::Pending,
    Item::Tickets,
    Item::Mods,
    Item::Limits,
    Item::Reboot,
    Item::Off,
    Item::Debug,
];

/// The menu's rows: Updates first, debug last.
pub(super) fn items(frame: &Frame) -> &'static [Item] {
    let end = ITEMS.len() - usize::from(!frame.settings.is_debug);
    &ITEMS[..end]
}

impl State {
    pub(super) fn menu_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let items = items(frame);
        self.menu.step(keys.up_down, items.len(), MENU_WINDOW);
        self.menu.scroll(keys.scroll, items.len(), MENU_WINDOW);
        let mut act = keys.is_pressed(Key::A);
        if let Some(i) = keys.row {
            self.menu.tap(i, items.len(), MENU_WINDOW);
            act = true;
        }
        if !act {
            return Effect::None;
        }
        match items[self.menu.cursor().min(items.len() - 1)] {
            Item::Updates => {
                self.updates.open(frame.app.homebrew.has_ready());
                self.page = Page::Updates;
            }
            Item::Settings => {
                self.setting = Place::headed(&SETTINGS_HEADINGS);
                self.edited.begin(frame.app.wanted(&frame.settings));
                self.games.begin(frame.app);
                self.page = Page::Settings;
            }
            Item::Pending => {
                let count = self.pending.count().filter(|count| *count > 0);
                if let Some(count) = count.filter(|_| !frame.app.state.is_installing()) {
                    return Effect::Ask(Ask::Pending(count));
                }
                self.refresh_pending();
            }
            Item::Reboot => return Effect::Ask(Ask::Power(Power::Reboot)),
            Item::Off => return Effect::Ask(Ask::Power(Power::Off)),
            Item::Log => {
                self.log_offset = None;
                self.page = Page::Log;
            }
            Item::Tickets => {
                self.tickets.open();
                self.page = Page::Tickets;
            }
            Item::Mods => {
                self.mods.open();
                self.page = Page::Mods;
            }
            Item::Limits => {
                self.limits.open();
                self.page = Page::Limits;
            }
            Item::Notes => return Effect::Notes,
            Item::Debug => self.page = Page::Debug,
        }
        Effect::None
    }

    /// What A does to the row under the cursor.
    pub(super) fn menu_controls(&self, frame: &Frame) -> Vec<Control> {
        let items = items(frame);
        let label = match items[self.menu.cursor().min(items.len() - 1)] {
            Item::Updates
            | Item::Settings
            | Item::Log
            | Item::Notes
            | Item::Tickets
            | Item::Mods
            | Item::Limits
            | Item::Debug => Some(Label::ControlOpen),
            Item::Pending => self.pending.count().is_some_and(|count| count > 0).then_some(Label::ControlRemove),
            Item::Reboot => Some(Label::ControlReboot),
            Item::Off => Some(Label::ControlPowerOff),
        };
        label.map(|label| Control::named(&[Key::A], label)).into_iter().collect()
    }

    #[inline(never)]
    #[optimize(speed)]
    pub(super) fn menu_top(&self, frame: &Frame, meter: &Meter) -> Top {
        let live = meter.live.as_ref();
        let console = vec![
            Gauge::new(language::text(Label::GaugeModel), frame.status.model.as_str()),
            Gauge::new(language::text(Label::GaugeSystem), frame.status.firmware.as_str()),
            Gauge::new(language::text(Label::GaugeRam), meter::megabytes(frame.status.ram)),
            Gauge::new(language::text(Label::GaugeAddress), frame.status.ip.as_str()),
            Gauge::new(language::text(Label::FactUptime), screens::clock(frame.app.state.uptime().as_secs())),
        ];
        let core = |core: &Core| {
            let Some(&load) = core.load.back() else {
                return Gauge::new(
                    &language::fill(Label::GaugeCore, &[&core.id.to_string()]),
                    language::text(Label::GaugeSystem),
                );
            };
            Gauge::new(
                &language::fill(Label::GaugeCore, &[&core.id.to_string()]),
                language::fill(Label::PercentSmall, &[&load.to_string()]),
            )
            .with_level(load)
        };
        let memory = live.map(|readings| meter::pool(language::text(Label::GaugeAppRam), readings.memory.app_share()));
        let load = meter.cores.iter().map(core).chain(memory).collect();
        let clock =
            live.map_or(String::new(), |readings| language::fill(Label::PanelClock, &[&readings.mhz.to_string()]));
        let network = vec![
            Gauge::new(
                language::text(Label::GaugeWifi),
                live.map_or(language::UNKNOWN.into(), |readings| {
                    language::fill(
                        Label::GaugeWifiBars,
                        &[readings.network.as_deref().unwrap_or(language::UNKNOWN), &readings.wifi.to_string()],
                    )
                }),
            ),
            Gauge::new(language::text(Label::GaugeReceive), meter::rate(meter.receive)),
            Gauge::new(language::text(Label::GaugeSend), meter::rate(meter.send)),
            Gauge::new(language::text(Label::GaugeDevices), language::count(frame.app.state.device_count() as u64)),
        ];
        let store = |label: &str, free: u64, total: u64| {
            let used = meter::percent(total.saturating_sub(free), total);
            Gauge::new(label, language::fill(Label::FilesFree, &[&language::size(free)])).with_level(used)
        };
        let sd = frame.status.sd.map(|space| store(language::text(Label::GaugeSdCard), space.free, space.total));
        let nand = frame.status.nand.map(|space| store(language::text(Label::GaugeNand), space.free, space.total));
        let power = match live {
            Some(readings) => meter::power(readings.battery, readings.is_charging, readings.heat),
            None => meter::power(frame.status.battery, frame.status.is_charging, None),
        };
        let [home, dsiware] = self.limits.gauges();
        let storage = sd.into_iter().chain(nand).chain([home, dsiware, power]).collect();
        let panels = vec![
            Panel::new(language::text(Label::PanelConsole), console),
            Panel::new(language::text(Label::PanelLoad), load).with_note(clock),
            Panel::new(language::text(Label::PanelNetwork), network),
            Panel::new(language::text(Label::PanelStoragePower), storage),
        ];
        Top::System(panels)
    }

    #[inline(never)]
    #[optimize(speed)]
    pub(super) fn menu_bottom(&self, frame: &Frame) -> Bottom {
        let items = items(frame);
        let ready = frame.app.homebrew.ready().map(|ready| language::fill(Label::ValueReady, &[&ready.version]));
        let pending = self.pending.count();
        let counted = |count: Option<usize>| count.map_or_default(|count| language::count(count as u64));
        let lines = frame.app.state.log_len();
        let rows = self.menu.list(items.len(), MENU_WINDOW, |i| {
            let row = |name: &str, value: String, tone: Tone, opens: Opens| MenuRow {
                name: name.into(),
                value,
                note: String::new(),
                tone,
                opens,
                is_enabled: true,
            };
            match items[i] {
                Item::Updates => {
                    let (value, tone) = match &ready {
                        Some(version) => (version.clone(), Tone::Good),
                        None => (String::new(), Tone::Muted),
                    };
                    row(language::text(Label::MenuUpdates), value, tone, Opens::Page)
                }
                Item::Settings => row(language::text(Label::MenuSettings), String::new(), Tone::Muted, Opens::Page),
                Item::Log => row(
                    language::text(Label::MenuLog),
                    language::counted(Label::MenuLogLines, lines),
                    Tone::Muted,
                    Opens::Page,
                ),
                Item::Notes => row(language::text(Label::MenuReleaseNotes), String::new(), Tone::Muted, Opens::Page),
                Item::Pending => {
                    let tone = if pending.is_some_and(|count| count > 0) { Tone::Warn } else { Tone::Muted };
                    let value = pending
                        .map_or_else(|| language::PENDING.to_string(), |count| language::count(u64::from(count)));
                    row(language::text(Label::MenuPending), value, tone, Opens::Nothing)
                }
                Item::Tickets => row(
                    language::text(Label::MenuUnusedTickets),
                    counted(self.tickets.count()),
                    Tone::Muted,
                    Opens::Page,
                ),
                Item::Mods => {
                    row(language::text(Label::MenuUnusedMods), counted(self.mods.count()), Tone::Muted, Opens::Page)
                }
                Item::Limits => {
                    let (value, tone) = self.limits.menu_row();
                    row(language::text(Label::MenuHomeLimits), value, tone, Opens::Page)
                }
                Item::Reboot => row(language::text(Label::MenuReboot), String::new(), Tone::Muted, Opens::Nothing),
                Item::Off => row(language::text(Label::MenuPowerOff), String::new(), Tone::Muted, Opens::Nothing),
                Item::Debug => row(language::text(Label::MenuDebug), String::new(), Tone::Muted, Opens::Page),
            }
        });
        Bottom::Menu(Menu {
            title: language::string(Label::HeadSystem),
            note: format!("{} {}", server::NAME, server::VERSION),
            has_back: false,
            rows,
            shift: self.menu.shift(items.len(), MENU_WINDOW),
            actions: Vec::new(),
            header: None,
            picker: None,
        })
    }
}
