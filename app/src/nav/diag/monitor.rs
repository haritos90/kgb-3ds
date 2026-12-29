//! Debug: a minute of load and traffic as graphs.

use server::platform::Space;
use server::state::Kind;
use ui::Label;
use ui::model::{Gauge, Graph, MenuRow, Monitor, Opens, Panel, Tone, Trace};

use crate::app::App;
use crate::language;
use crate::meter::{Meter, Traffic, megabytes, percent, pool, power, rate, used_of};
use crate::platform::{Areas, Memory};
use crate::view::Status;

/// Rows of the bottom list.
pub const ROWS: usize = 12;
/// One colour per core's line.
const TONES: [Tone; 3] = [Tone::Accent, Tone::Good, Tone::Warn];

pub fn top(meter: &Meter, status: &Status) -> Monitor {
    // An unmeasured core has a word, no line.
    let mut tones = TONES.into_iter();
    let cores = meter.cores.iter().map(|core| {
        let label = language::fill(Label::MonitorCore, &[&core.id.to_string()]);
        match core.load.back() {
            Some(load) => Trace {
                label,
                value: language::fill(Label::PercentSmall, &[&load.to_string()]),
                tone: tones.next().unwrap_or(Tone::Plain),
                points: core.load.iter().copied().collect(),
            },
            None => Trace { label, value: language::string(Label::GaugeSystem), tone: Tone::Muted, points: Vec::new() },
        }
    });
    // Both lines share the scale of the busier one.
    let peak = meter.traffic.iter().map(|sample| sample.receive.max(sample.send)).max().unwrap_or(0).max(1024);
    let traffic = |label: &str, now: u64, tone: Tone, pick: fn(&Traffic) -> u64| {
        let mut points = Vec::with_capacity(meter.traffic.len());
        for sample in &meter.traffic {
            points.push(percent(pick(sample), peak));
        }
        Trace { label: label.into(), value: rate(now), tone, points }
    };
    let graphs = vec![
        Graph { title: language::string(Label::MonitorCpu), traces: cores.collect() },
        Graph {
            title: language::string(Label::PanelNetwork),
            traces: vec![
                traffic(language::text(Label::MonitorIn), meter.receive, Tone::Accent, |sample| sample.receive),
                traffic(language::text(Label::MonitorOut), meter.send, Tone::Good, |sample| sample.send),
            ],
        },
    ];
    let areas = meter.live.as_ref().map_or(Vec::new(), |live| {
        let Areas { application, system, base } = live.memory.areas;
        vec![
            pool(language::text(Label::AreaApplication), application).with_history(meter.memory.application.to_vec()),
            pool(language::text(Label::AreaSystem), system).with_history(meter.memory.system.to_vec()),
            pool(language::text(Label::AreaBase), base).with_history(meter.memory.base.to_vec()),
        ]
    });
    let card = Gauge::new(
        language::text(Label::GaugeCardBusy),
        language::fill(Label::PercentSmall, &[&meter.card_busy.to_string()]),
    )
    .with_level(meter.card_busy);
    let sd = match status.sd {
        Some(Space { free, total }) => Gauge::new(language::text(Label::FactSdFree), language::size(free))
            .with_level(percent(total.saturating_sub(free), total)),
        None => Gauge::new(language::text(Label::FactSdFree), language::UNKNOWN),
    };
    let battery = meter.live.as_ref().map_or(power(status.battery, status.is_charging, None), |live| {
        power(live.battery, live.is_charging, live.heat)
    });
    let panels = vec![
        Panel::new(language::text(Label::PanelMemory), areas).with_note(megabytes(status.ram)),
        Panel::new(language::text(Label::PanelCardPower), vec![card, sd, battery]),
    ];
    Monitor { graphs, panels }
}

/// What the graphs leave out, for the bottom screen.
pub fn rows(meter: &Meter, app: &App, status: &Status) -> Vec<MenuRow> {
    let (all, queued) = app.state.with_transfers(|list| {
        (list.len(), list.iter().filter(|transfer| transfer.job().kind == Kind::Queued).count())
    });
    let buffers = match app.plat.socket_buffers() {
        Some((receive, send)) if receive > 0 => {
            language::fill(Label::MonitorBuffers, &[&(receive / 1024).to_string(), &(send / 1024).to_string()])
        }
        _ => language::string(Label::DebugDefault),
    };
    let wifi = meter.live.as_ref().map_or(language::UNKNOWN.into(), |live| {
        language::fill(
            Label::GaugeWifiBars,
            &[live.network.as_deref().unwrap_or(language::UNKNOWN), &live.wifi.to_string()],
        )
    });
    let pooled = |of: fn(&Memory) -> Space| {
        meter.live.as_ref().map_or(language::UNKNOWN.into(), |live| used_of(of(&live.memory)))
    };
    let arm11 = meter.live.as_ref().map_or(language::UNKNOWN.into(), |live| {
        let cores = language::counted(Label::MonitorCores, meter.cores.len());
        language::fill(Label::MonitorArm11Value, &[&cores, &live.mhz.to_string()])
    });
    let row = |name: Label, value: String| MenuRow {
        name: language::string(name),
        value,
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Nothing,
        is_enabled: true,
    };
    vec![
        row(Label::GaugeWifi, wifi),
        row(Label::GaugeAddress, status.ip.clone()),
        row(Label::MonitorSocketBuffers, buffers),
        row(Label::DebugReadWaits, language::fill(Label::PercentSmall, &[&meter.read_waits.to_string()])),
        row(Label::DebugWriteWaits, language::fill(Label::PercentSmall, &[&meter.write_waits.to_string()])),
        row(
            Label::MonitorTransfers,
            language::fill(
                Label::MonitorTransfersValue,
                &[&language::count((all - queued) as u64), &language::count(queued as u64)],
            ),
        ),
        row(Label::MonitorAppMemory, pooled(Memory::app_share)),
        row(Label::MonitorAppHeap, pooled(|memory| memory.heap)),
        row(Label::MonitorLinearHeap, pooled(|memory| memory.linear)),
        row(Label::MonitorArm11, arm11),
        row(Label::MonitorArm9, language::string(Label::MonitorArm9Role)),
        row(Label::MonitorArm7, language::string(Label::MonitorArm7Role)),
    ]
}
