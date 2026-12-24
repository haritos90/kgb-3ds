//! What a job's row is made of: kinds, colours, figures.

use super::measure::TEXT_GAP;
use super::{clock, size};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::{Counts, JobDetail, Kind, Stage, Tone};
use crate::palette::Palette;
use crate::text::Text;

/// A kind's label: least width, and room at its ends.
const TAG_LEAST: i32 = 52;
const TAG_ENDS: i32 = 6;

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

/// A kind's label in the type that keeps tags narrow.
pub(super) fn tag_text(label: &str) -> Text {
    if Text::Fine.width(label) + TAG_ENDS <= TAG_LEAST { Text::Fine } else { Text::Tiny }
}

/// Room for the widest kind's tag; every tag lines up.
pub(super) fn tag_column(language: Language) -> i32 {
    let widths = Kind::ALL.iter().map(|kind| language.text(kind_label(*kind)));
    widths.map(|label| tag_text(label).width(label) + TAG_ENDS).max().unwrap_or_default().max(TAG_LEAST)
}

/// Done and total, each with its unit.
pub(super) fn amount(locale: Locale, done: u64, total: u64) -> String {
    let whole = size(done, locale);
    if total == 0 { whole } else { locale.language.fill(Label::AmountOf, &[&whole, &size(total, locale)]) }
}

/// How far a job came, in what it counts.
fn progress(locale: Locale, detail: &JobDetail) -> String {
    let Locale { language, marks } = locale;
    let (done, total) = (marks.count(detail.done), marks.count(detail.total));
    match detail.counts {
        Counts::Titles => language.counted_with(Label::AmountOfTitles, detail.total as usize, &[&done, &total]),
        Counts::Items => language.fill(Label::AmountOf, &[&done, &total]),
        Counts::Bytes if detail.done == detail.total => size(detail.total, locale),
        Counts::Bytes => amount(locale, detail.done, detail.total),
    }
}

/// How fast a running job goes, or what it found.
fn pace(locale: Locale, detail: &JobDetail) -> Option<String> {
    let Locale { language, marks } = locale;
    match detail.counts {
        Counts::Titles if detail.found > 0 => {
            Some(format!("{} {}", language.text(Label::FactFound), marks.count(detail.found)))
        }
        Counts::Bytes if detail.stage == Stage::Running => {
            Some(language.fill(Label::RatePerSecond, &[&size(detail.rate, locale)]))
        }
        Counts::Titles | Counts::Items | Counts::Bytes => None,
    }
}

/// A job's figures, in the face that fits `room`.
pub(super) fn figures(locale: Locale, detail: &JobDetail, room: i32) -> (Vec<String>, Text) {
    let language = locale.language;
    let time = |label: Label, seconds: u64| language.fill(label, &[&clock(seconds)]);
    let mut texts: Vec<String> = Vec::new();
    texts.extend((detail.total > 0 || detail.done > 0).then(|| progress(locale, detail)));
    texts.extend(pace(locale, detail));
    match detail.stage {
        Stage::Waiting => {}
        Stage::Running => {
            texts.push(time(Label::JobSoFar, detail.elapsed));
            let left = || language.fill(Label::JobLeft, &[&detail.left.map_or("--".into(), clock)]);
            texts.extend((detail.counts == Counts::Bytes && detail.total > 0 || detail.left.is_some()).then(left));
        }
        Stage::Over => {
            texts.push(time(Label::JobTook, detail.elapsed));
            texts.extend((!detail.when.is_empty()).then(|| detail.when.clone()));
        }
    }
    let gaps = texts.len().saturating_sub(1) as i32 * TEXT_GAP;
    let fits = |texts: &[String], face: Text| texts.iter().map(|text| face.width(text)).sum::<i32>() + gaps <= room;
    if fits(&texts, Text::Caption) {
        return (texts, Text::Caption);
    }
    // The total gives way when even small type is wide.
    if !fits(&texts, Text::Read10) && detail.counts == Counts::Bytes {
        texts[0] = size(detail.done, locale);
    }
    (texts, Text::Read10)
}
