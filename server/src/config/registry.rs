//! Every setting: key, kind, default, labels and page row.

use lang::{Label, Language};

use super::field::{Choice, FolderPath, Number, PinCode, Spelled, Switch, Texts};
pub use super::field::{Kind, Spot, Value};
use super::marks::{self, Mark};
use super::names::{Direction, Lid, level_texts, number_texts};
use super::pacing;
use super::zone::ZoneSetting;
use super::{
    EditorKeys, Order, PORTS, Question, ScreensOff, ScreenshotKeys, Screenshots, Settings, TouchDelay,
    UNDO_SPACE_OFFERED, UndoSpace,
};
use crate::time::{self, OFFSETS, Zone, is_offset};

mod access;
mod entry;
mod file;
mod list;
mod music;
mod updates;

pub use entry::{Entry, Group, Row, Saved};
pub use file::{Line, read, set_pin, write};
pub use list::{HEADINGS, LIST, ListRow, is_under_its_need, setting_at};
pub use updates::UPDATES;

/// Every setting in file order; reading follows it too.
pub static ENTRIES: [Entry; 72] = [
    access::PIN,
    access::LINK_LIFE,
    access::SIGN_OUT_ALL,
    access::APPS,
    access::APP_PASSWORD,
    Entry::new(
        "autostart",
        &Switch { get: |settings| settings.has_autostart, set: |settings, on| settings.has_autostart = on },
    )
    .shown(Row::new(Group::Server, Label::SettingAutoStart).noting(&[Label::SettingAutoStartNote]))
    .reported(),
    Entry::new(
        "web",
        &Switch { get: |settings| settings.has_web_page, set: |settings, on| settings.has_web_page = on },
    )
    .shown(Row::new(Group::Restart, Label::SettingWebPage).noting(&[Label::SettingWebPageNote]))
    .reported(),
    Entry::new(
        "port",
        &Number {
            get: |settings| Some(settings.port),
            set: |settings, port| settings.port = port.unwrap_or(settings.port),
            offered: &PORTS,
            is_allowed: |port| port != 0,
            is_optional: false,
        },
    )
    .shown(Row::new(Group::Restart, Label::SettingPort).noting(&[Label::SettingPortNote])),
    Entry::new(
        "lid",
        &Choice::new(
            |settings| Lid::of(settings.serves_with_lid_closed),
            |settings, lid| settings.serves_with_lid_closed = lid.keeps_serving(),
        )
        .texts(Texts::Labels(|lid| match lid {
            Lid::Serve => Spelled {
                card: Label::SettingPreviewKeepServing,
                long: Some(Label::SettingLongKeepServing),
                ..Spelled::plain(Label::ValueKeepServing)
            },
            Lid::Sleep => Spelled { card: Label::SettingPreviewSleep, ..Spelled::plain(Label::ValueSleep) },
        }))
        .otherwise(Lid::Serve),
    )
    .shown(Row::new(Group::Console, Label::SettingLidClosed).noting(&[Label::SettingLidClosedNote]))
    .reported(),
    Entry::new(
        "screens_off",
        &Choice::new(|settings| settings.screens_off, |settings, after| settings.screens_off = after).texts(
            Texts::Labels(|after| {
                let card = match after {
                    ScreensOff::Never => Label::SettingPreviewNever,
                    ScreensOff::OneMinute => Label::SettingPreviewOneMinute,
                    ScreensOff::FiveMinutes => Label::SettingPreviewFiveMinutes,
                    ScreensOff::FifteenMinutes => Label::SettingPreviewFifteenMinutes,
                };
                Spelled { row: after.label(), ..Spelled::plain(card) }
            }),
        ),
    )
    .shown(Row::new(Group::Console, Label::SettingScreensOff).naming_default().noting(&[Label::SettingScreensOffNote]))
    .saved(Saved::UnlessDefault),
    Entry::new(
        "touch_delay",
        &Choice::new(|settings| settings.touch_delay, |settings, delay| settings.touch_delay = delay)
            .texts(Texts::Hundredths(TouchDelay::hundredths)),
    )
    .shown(Row::new(Group::Console, Label::SettingTouchDelay).naming_default().noting(&[Label::SettingTouchDelayNote]))
    .saved(Saved::UnlessDefault),
    Entry::new(
        "job_led",
        &Switch { get: |settings| settings.has_job_led, set: |settings, on| settings.has_job_led = on },
    )
    .shown(Row::new(Group::Console, Label::SettingJobLed).noting(&[Label::SettingJobLedNote]))
    .saved(Saved::UnlessDefault),
    Entry::new(
        "editor_keys",
        &Choice::new(|settings| settings.editor_keys, |settings, keys| settings.editor_keys = keys).texts(
            Texts::Labels(|keys| match keys {
                EditorKeys::Standard => Spelled::plain(Label::ValueStandard),
                EditorKeys::Vim => Spelled::plain(Label::ValueVim),
            }),
        ),
    )
    .shown(Row::new(Group::Console, Label::SettingEditorKeys).naming_default().noting(&[Label::SettingEditorKeysNote]))
    .saved(Saved::UnlessDefault),
    Entry::new("mdns", &Switch { get: |settings| settings.has_mdns, set: |settings, on| settings.has_mdns = on })
        .shown(Row::new(Group::Restart, Label::SettingBonjour).noting(&[Label::SettingBonjourNote]))
        .reported(),
    Entry::new(
        "date",
        &Choice::new(|settings| settings.date, |settings, date| settings.date = date)
            .texts(Texts::Formats(time::format_date)),
    )
    .shown(Row::new(Group::Console, Label::SettingDate).naming_default())
    .saved(Saved::UnlessDefault)
    .reported(),
    Entry::new(
        "time",
        &Choice::new(|settings| settings.time, |settings, time| settings.time = time)
            .texts(Texts::Formats(time::format_time)),
    )
    .shown(Row::new(Group::Console, Label::SettingTime).naming_default())
    .saved(Saved::UnlessDefault)
    .reported(),
    // NAND access goes with the debug options.
    Entry::new(
        "debug",
        &Switch {
            get: |settings| settings.is_debug,
            set: |settings, on| {
                settings.is_debug = on;
                settings.is_nand_on &= on;
            },
        },
    )
    .shown(Row::new(Group::Debug, Label::SettingDebugOptions).noting(&[Label::SettingDebugOptionsNote]))
    .saved(Saved::UnlessDefault),
    Entry::new(
        "nand",
        &Switch { get: Settings::has_nand_access, set: |settings, on| settings.is_nand_on = on && settings.is_debug },
    )
    .shown(Row::new(Group::Restart, Label::SettingNandAccess).noting(&[Label::SettingNandAccessNote]))
    .needing("debug")
    .asking_first()
    .saved(Saved::UnlessDefault),
    Entry::new(
        "nand_pin",
        &PinCode { get: |settings| settings.nand_pin, set: |settings, pin| settings.nand_pin = pin },
    )
    .shown(Row::new(Group::Debug, Label::SettingNewNandPin).noting(&[Label::SettingNewNandPinNote]))
    .needing("nand")
    .saved(Saved::UnlessDefault),
    Entry::new(
        "theme",
        &Choice::new(|settings| settings.theme, |settings, theme| settings.theme = theme)
            .texts(Texts::Labels(|theme| Spelled::plain(theme.label()))),
    )
    .shown(Row::new(Group::Display, Label::SettingTheme).naming_default().noting(&[Label::SettingThemeNote])),
    Entry::new(
        "web_theme",
        &Choice::new(|settings| settings.web_theme, |settings, theme| settings.web_theme = theme)
            .texts(Texts::Labels(|theme| Spelled::plain(theme.label()))),
    )
    .shown(Row::new(Group::Display, Label::SettingWebTheme).naming_default().noting(&[Label::SettingWebThemeNote]))
    .saved(Saved::UnlessDefault)
    .reported(),
    Entry::new(
        "language",
        &Choice::new(|settings| settings.language, |settings, language| settings.language = language)
            .texts(Texts::Own(Language::name)),
    )
    .shown(Row::new(Group::Display, Label::SettingLanguage).naming_default().noting(&[Label::SettingLanguageNote])),
    Entry::new(
        "tab_animation",
        &Switch { get: |settings| settings.has_tab_animation, set: |settings, on| settings.has_tab_animation = on },
    )
    .shown(Row::new(Group::Display, Label::SettingTabAnimation).noting(&[Label::SettingTabAnimationNote]))
    .saved(Saved::UnlessDefault),
    Entry::new(
        "status_marks",
        &Switch { get: |settings| settings.has_status_marks, set: |settings, on| settings.has_status_marks = on },
    )
    .shown(Row::new(Group::Display, Label::SettingStatusMarks).noting(&[Label::SettingStatusMarksNote]))
    .saved(Saved::UnlessDefault),
    // Former marks: read after the language, before the format's key.
    Entry::new("decimal", &Choice::new(|_| Mark::None, marks::carry_decimal).allowing(Mark::is_decimal))
        .saved(Saved::Never),
    Entry::new("thousands", &Choice::new(|_| Mark::None, marks::carry_thousands)).saved(Saved::Never),
    Entry::new(
        "number_format",
        &Choice::new(|settings| settings.number_format, |settings, format| settings.number_format = format)
            .texts(Texts::Sampled(number_texts)),
    )
    .shown(
        Row::new(Group::Console, Label::SettingNumberFormat).naming_default().noting(&[Label::SettingNumberFormatNote]),
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "files_sort",
        &Choice::new(|settings| settings.files.order.key, |settings, key| settings.files.order.key = key),
    ),
    Entry::new(
        "files_order",
        &Choice::new(
            |settings| Direction::of(settings.files.order.is_descending),
            |settings, direction| settings.files.order.is_descending = direction.is_descending(),
        ),
    ),
    Entry::new(
        "files_sizes",
        &Switch { get: |settings| settings.files.has_sizes, set: |settings, on| settings.files.has_sizes = on },
    ),
    Entry::new(
        "files_dates",
        &Switch { get: |settings| settings.files.has_dates, set: |settings, on| settings.files.has_dates = on },
    ),
    Entry::new(
        "files_hidden",
        &Switch { get: |settings| settings.files.has_hidden, set: |settings, on| settings.files.has_hidden = on },
    ),
    // A key alone takes its usual direction.
    Entry::new(
        "titles_sort",
        &Choice::new(|settings| settings.titles.order.key, |settings, key| settings.titles.order = Order::by(key)),
    ),
    Entry::new(
        "titles_order",
        &Choice::new(
            |settings| Direction::of(settings.titles.order.is_descending),
            |settings, direction| settings.titles.order.is_descending = direction.is_descending(),
        ),
    ),
    Entry::new(
        "titles_filter",
        &Choice::new(|settings| settings.titles.filter, |settings, filter| settings.titles.filter = filter),
    ),
    Entry::new(
        "titles_parts",
        &Switch {
            get: |settings| settings.titles.columns.has_parts,
            set: |settings, on| settings.titles.columns.has_parts = on,
        },
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "titles_regions",
        &Switch {
            get: |settings| settings.titles.columns.has_regions,
            set: |settings, on| settings.titles.columns.has_regions = on,
        },
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "titles_versions",
        &Switch {
            get: |settings| settings.titles.columns.has_versions,
            set: |settings, on| settings.titles.columns.has_versions = on,
        },
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "titles_sizes",
        &Switch {
            get: |settings| settings.titles.columns.has_sizes,
            set: |settings, on| settings.titles.columns.has_sizes = on,
        },
    )
    .saved(Saved::UnlessDefault),
    Entry::new("reader_size", &Choice::new(|settings| settings.reader, |settings, size| settings.reader = size))
        .saved(Saved::UnlessDefault),
    Entry::new(
        "store_region",
        &Choice::new(|settings| settings.store_region, |settings, region| settings.store_region = region),
    )
    .saved(Saved::UnlessDefault),
    // Former keys, read until the next save.
    updates::HOMEBREW_CHECK,
    updates::UPDATE_CHECK,
    updates::HOMEBREW_LIST_CHECK,
    updates::APP_CHECK,
    updates::HOMEBREW_AT_START,
    updates::GAMES_AT_START,
    Entry::new(
        "undo_space",
        &Choice::new(|settings| settings.undo_space, |settings, size| settings.undo_space = size)
            .texts(Texts::Megabytes(UndoSpace::megabytes)),
    )
    .shown_if(
        UNDO_SPACE_OFFERED,
        Row::new(Group::System, Label::SettingUndoSpace).naming_default().noting(&[
            Label::SetupUndoWhat,
            Label::SetupUndoScope,
            Label::SetupUndoFull,
            Label::SetupUndoLarge,
        ]),
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "home_log",
        &Choice::new(|settings| settings.home_log, |settings, level| settings.home_log = level)
            .texts(Texts::Labels(level_texts)),
    )
    .shown(Row::new(Group::System, Label::SettingHomeLog).naming_default())
    .saved(Saved::UnlessDefault),
    // Never chosen, it follows the debug options.
    Entry::new(
        "system_log",
        &Choice::new(Settings::system_log_level, |settings, level| settings.system_log = Some(level))
            .texts(Texts::Labels(level_texts)),
    )
    .shown(Row::new(Group::System, Label::SettingSystemLog).naming_default())
    .saved(Saved::While(|settings| settings.system_log.is_some())),
    Entry::new(
        "screenshot_keys",
        &Choice::new(|settings| settings.screenshot_keys, |settings, keys| settings.screenshot_keys = keys).texts(
            Texts::Labels(|keys| match keys {
                ScreenshotKeys::XAndY => Spelled::plain(Label::ValueXAndY),
                ScreenshotKeys::ZlAndZr => Spelled::plain(Label::ValueZlAndZr),
            }),
        ),
    )
    .shown(
        Row::new(Group::Screenshots, Label::SettingScreenshotKeys)
            .naming_default()
            .noting(&[Label::SettingScreenshotKeysNote]),
    )
    .needing_new_3ds()
    .saved(Saved::UnlessDefault),
    Entry::new(
        "screenshots",
        &Choice::new(|settings| settings.screenshots, |settings, layout| settings.screenshots = layout).texts(
            Texts::Labels(|layout| match layout {
                Screenshots::Merged => {
                    Spelled { row: Label::ValueBothInOne, ..Spelled::plain(Label::SettingPreviewBothInOne) }
                }
                Screenshots::Apart => {
                    Spelled { row: Label::ValueApart, ..Spelled::plain(Label::SettingPreviewTopAndBottomApart) }
                }
            }),
        ),
    )
    .shown(
        Row::new(Group::Screenshots, Label::SettingScreenshots)
            .naming_default()
            .noting(&[Label::SettingScreenshotsNote]),
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "screenshot_folder",
        &FolderPath {
            get: |settings| settings.screenshot_folder,
            set: |settings, folder| settings.screenshot_folder = folder,
        },
    )
    .shown(Row::new(Group::Screenshots, Label::SettingFolder).naming_default())
    .saved(Saved::UnlessDefault),
    music::FOLDER,
    music::LID_KEYS,
    music::SHUFFLE,
    music::REPEAT,
    music::VOLUME,
    // The former key: read as a plain offset until saved.
    Entry::new(
        "utc_offset",
        &Number {
            get: |settings| match settings.zone {
                Some(Zone::Offset(minutes)) => Some(minutes),
                _ => None,
            },
            set: |settings, minutes| settings.zone = minutes.map(Zone::Offset),
            offered: &OFFSETS,
            is_allowed: |minutes| is_offset(i64::from(minutes)),
            is_optional: true,
        },
    )
    .saved(Saved::Never),
    Entry::new("zone", &ZoneSetting).saved(Saved::UnlessDefault),
    // Transfer pacing: bytes per call, pauses in milliseconds.
    Entry::new("read_size", &pacing::READ_SIZE).saved(Saved::UnlessDefault),
    Entry::new("write_size", &pacing::WRITE_SIZE).saved(Saved::UnlessDefault),
    Entry::new("read_pause", &pacing::READ_PAUSE).saved(Saved::UnlessDefault),
    Entry::new("write_pause", &pacing::WRITE_PAUSE).saved(Saved::UnlessDefault),
    Entry::new("socket_buffer", &pacing::SOCKET_BUFFER).saved(Saved::UnlessDefault),
    Entry::new("receive_buffer", &pacing::RECEIVE_BUFFER).saved(Saved::UnlessDefault),
    Entry::new("send_buffer", &pacing::SEND_BUFFER).saved(Saved::UnlessDefault),
    Entry::new("socket_service", &pacing::SOCKET_SERVICE).saved(Saved::UnlessDefault),
    // A start question, once answered; a bad word asks again.
    Entry::new(
        "answered_app_check",
        &Switch {
            get: |settings| settings.answered.has(Question::AppCheck),
            set: |settings, on| settings.answered.set(Question::AppCheck, on),
        },
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "answered_undo_space",
        &Switch {
            get: |settings| settings.answered.has(Question::UndoSpace),
            set: |settings, on| settings.answered.set(Question::UndoSpace, on),
        },
    )
    .saved(Saved::UnlessDefault),
    Entry::new(
        "answered_lid",
        &Switch {
            get: |settings| settings.answered.has(Question::Lid),
            set: |settings, on| settings.answered.set(Question::Lid, on),
        },
    )
    .saved(Saved::UnlessDefault),
    // Read only to answer it as expired, never shown.
    Entry::new(
        "retired_pin",
        &PinCode { get: |settings| settings.retired_pin, set: |settings, pin| settings.retired_pin = pin },
    )
    .saved(Saved::UnlessDefault),
];

/// How many rows the Settings page has.
const PAGE_ROWS: usize = page_rows();

const fn page_rows() -> usize {
    let (mut rows, mut at) = (0, 0);
    while at < ENTRIES.len() {
        rows += ENTRIES[at].row.is_some() as usize;
        at += 1;
    }
    rows
}

/// A row of the Settings page and its setting.
#[derive(Clone, Copy)]
pub struct PageRow {
    pub entry: &'static Entry,
    pub row: Row,
}

/// The Settings page: by group, then in the file's order.
pub static PAGE: [PageRow; PAGE_ROWS] = page();

const fn page() -> [PageRow; PAGE_ROWS] {
    // Every place is filled below.
    let mut page = [PageRow { entry: &ENTRIES[0], row: Row::new(Group::Access, Label::SettingPin) }; PAGE_ROWS];
    let (mut filled, mut group) = (0, 0);
    while group < Group::COUNT {
        let mut at = 0;
        while at < ENTRIES.len() {
            if let Some(row) = ENTRIES[at].row
                && row.group as usize == group
            {
                page[filled] = PageRow { entry: &ENTRIES[at], row };
                filled += 1;
            }
            at += 1;
        }
        group += 1;
    }
    page
}

#[cfg(test)]
mod tests;
