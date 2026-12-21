//! Pieces the transfer list and panel share.

use super::measure::{HAIRLINE, STROKE};
use super::parts::Rect;
use super::pill::tag_w;
use super::{clock, size};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::{Counts, JobDetail, Kind, Tone};
use crate::palette::Palette;

/// The speed chart: a minute of points over dashes.
const CHART_POINTS: usize = 60;
const DASH_PITCH: usize = 5;
const DASH_WIDTH: i32 = 2;
/// The share of the chart's height the peak reaches.
const CHART_RISE: f32 = 25.0 / 32.0;

pub(super) fn kind_label(kind: Kind) -> Label {
    match kind {
        Kind::Upload => Label::KindUpload,
        Kind::Replace => Label::KindReplace,
        Kind::Download => Label::KindDownload,
        Kind::Install => Label::KindInstall,
        Kind::Update => Label::KindUpdate,
        Kind::Downgrade => Label::KindDowngrade,
        Kind::Queued => Label::KindQueued,
        Kind::Hash => Label::KindChecksum,
        Kind::Files => Label::KindFiles,
        Kind::Delete => Label::ActionDelete,
        Kind::Copy => Label::ActionCopy,
        Kind::Move => Label::ActionMove,
        Kind::Rename => Label::ActionRename,
        Kind::NewFolder => Label::ControlNewFolder,
        Kind::Scan => Label::KindScan,
        Kind::Check => Label::KindCheck,
        Kind::Uninstall => Label::KindUninstall,
    }
}

/// A kind's colour: its label's face, bar and line.
pub(super) fn kind_color(colors: &Palette, kind: Kind) -> u32 {
    match kind {
        Kind::Upload | Kind::Replace => colors.upload_job,
        Kind::Download => colors.download_job,
        Kind::Install => colors.install_job,
        Kind::Update => colors.update_job,
        Kind::Check | Kind::Hash | Kind::Scan => colors.check_job,
        Kind::Files | Kind::Delete | Kind::Copy | Kind::Move | Kind::Rename | Kind::NewFolder => colors.files_job,
        Kind::Queued => colors.muted_text,
        // Removing a title or its newer version is a caution.
        Kind::Uninstall | Kind::Downgrade => colors.warning,
    }
}

/// A kind label's face and the ink of its word.
#[derive(Clone, Copy)]
pub(super) struct KindLook {
    pub fill: u32,
    pub ink: u32,
}

/// A label's face is its kind's colour, plain when lit.
pub(super) fn kind_look(canvas: &Canvas, kind: Kind) -> KindLook {
    let colors = canvas.palette;
    let color = kind_color(colors, kind);
    // A lit row's warning face is too near every fill.
    if canvas.is_lit() {
        KindLook { fill: colors.selected_tag, ink: color }
    } else {
        KindLook { fill: color, ink: colors.on_job }
    }
}

/// A bar's colour: its kind's, unless it ended badly.
pub(super) fn bar_ink(colors: &Palette, tone: Tone, kind: Kind) -> u32 {
    match tone {
        Tone::Bad | Tone::Warn => colors.tone(tone),
        _ => kind_color(colors, kind),
    }
}

/// Room for the widest kind's tag; every tag lines up.
pub(super) fn tag_column(language: Language) -> i32 {
    Kind::ALL.iter().map(|kind| tag_w(language.text(kind_label(*kind)))).max().unwrap_or_default()
}

/// Done and total, each with its unit.
pub(super) fn amount(locale: Locale, done: u64, total: u64) -> String {
    let whole = size(done, locale);
    if total == 0 { whole } else { locale.language.fill(Label::AmountOf, &[&whole, &size(total, locale)]) }
}

/// Done, speed, elapsed and ETA, each with its label.
pub(super) fn job_facts(locale: Locale, job_detail: &JobDetail) -> [(&'static str, String); 4] {
    let Locale { language, marks } = locale;
    let of = |label| {
        language.counted_with(
            label,
            job_detail.total as usize,
            &[&marks.count(job_detail.done), &marks.count(job_detail.total)],
        )
    };
    let (done, second, value) = match job_detail.counts {
        Counts::Titles => (of(Label::AmountOfTitles), Label::FactFound, marks.count(job_detail.found)),
        Counts::Items => (
            language.fill(Label::AmountOf, &[&marks.count(job_detail.done), &marks.count(job_detail.total)]),
            Label::FactSpeed,
            "--".into(),
        ),
        Counts::Bytes => (
            amount(locale, job_detail.done, job_detail.total),
            Label::FactSpeed,
            language.fill(Label::RatePerSecond, &[&size(job_detail.rate, locale)]),
        ),
    };
    [
        (language.text(Label::FactDone), done),
        (language.text(second), value),
        (language.text(Label::FactElapsed), clock(job_detail.elapsed)),
        (language.text(Label::FactEta), job_detail.left.map_or("--".into(), clock)),
    ]
}

/// The fastest speed of the last minute.
pub(super) fn peak_rate(locale: Locale, peak: u32) -> String {
    locale.language.fill(Label::PeakRate, &[&size(u64::from(peak), locale)])
}

/// The last minute of speed, newest at the right edge.
pub(super) fn chart(canvas: &mut Canvas, rect: Rect, (history, peak): (&[u32], u32), ink: u32) {
    let colors = canvas.palette;
    for x in (0..rect.w).step_by(DASH_PITCH) {
        canvas.rect(rect.x + x, rect.y + rect.h / 2, DASH_WIDTH, HAIRLINE, colors.divider);
    }
    let recent = &history[history.len().saturating_sub(CHART_POINTS)..];
    let top = recent.iter().copied().max().unwrap_or(0).max(peak).max(1) as f32;
    let step = (rect.w - 2) as f32 / (CHART_POINTS - 1) as f32;
    let rise = (rect.h - 2) as f32 * CHART_RISE;
    let point = |i: usize| {
        let x = (rect.w - 1) as f32 - (recent.len() - 1 - i) as f32 * step;
        (x, (rect.h - 2) as f32 - recent[i] as f32 / top * rise)
    };
    let mut mask = canvas.spare_mask(rect.w, rect.h);
    for i in 0..recent.len() {
        mask.line(point(i.saturating_sub(1)), point(i), STROKE);
    }
    mask.paint(canvas, rect.x, rect.y, ink);
    canvas.give_back(mask);
}
