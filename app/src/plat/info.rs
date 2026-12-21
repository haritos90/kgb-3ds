//! Facts about the console.

use std::ffi::{CStr, c_char};
use std::time::Instant;

use ctru_sys::{
    AM_GetTWLPartitionInfo, AM_TWLPartitionInfo, CFG_LANGUAGE_DE, CFG_LANGUAGE_EN, CFG_LANGUAGE_JP, CFG_LANGUAGE_KO,
    CFG_LANGUAGE_RU, CFG_LANGUAGE_TW, CFG_LANGUAGE_ZH, CFG_Language, CFG_REGION_USA, CFGU_GetSystemLanguage,
    MCUHWC_GetBatteryLevel, MCUHWC_GetBatteryPcbTemperature, OS_VersionBin, PTMU_GetBatteryChargeState,
    PTMU_GetBatteryLevel, PTMU_GetShellState, RUNFLAG_APTREINIT, envGetSystemRunFlags, osGetSystemVersionDataString,
    svcGetSystemInfo,
};
use server::firm::Luma;
use server::platform::Space;
use server::time::{DateFormat, Formats, TimeFormat};
use ui::Label;

use crate::period::LID_EVERY;
use crate::platform::Battery;

pub(super) const MODELS: [Label; 6] = [
    Label::Model3ds,
    Label::Model3dsXl,
    Label::ModelNew3ds,
    Label::Model2ds,
    Label::ModelNew3dsXl,
    Label::ModelNew2dsXl,
];
/// Room for the version text, such as `11.17.0-50J`.
const VERSION_TEXT_BYTES: usize = 64;
/// ptm:u counts the charge in five steps.
const PTM_LEVEL_STEPS: u8 = 5;
const PTM_STEP_PERCENT: u8 = 20;
/// Luma3DS answers svcGetSystemInfo of this type.
const LUMA_INFO: u32 = 0x10000;
/// Its packed version, commit and settings storage.
const LUMA_VERSION: i32 = 0;
const LUMA_COMMIT: i32 = 1;
const LUMA_SD_MODE: i32 = 0x203;

/// The text before the first NUL, as C writes it.
pub(super) fn text_until_nul(bytes: &[u8]) -> String {
    let text = CStr::from_bytes_until_nul(bytes).map_or(bytes, CStr::to_bytes);
    String::from_utf8_lossy(text).into_owned()
}

/// One byte a cfg:u call fills, when it answers.
pub(super) fn config_byte(read: unsafe extern "C" fn(*mut u8) -> ctru_sys::Result) -> Option<u8> {
    let mut value = 0u8;
    // SAFETY: `read` is a cfg:u getter; `value` is live.
    (unsafe { read(&raw mut value) } >= 0).then_some(value)
}

pub(super) fn firmware() -> String {
    let mut nver = OS_VersionBin::default();
    let mut cver = OS_VersionBin::default();
    let mut buffer = [0 as c_char; VERSION_TEXT_BYTES];
    // SAFETY: two live versions and `buf.len()` bytes of room.
    if unsafe { osGetSystemVersionDataString(&raw mut nver, &raw mut cver, buffer.as_mut_ptr(), buffer.len() as u32) }
        >= 0
    {
        return text_until_nul(&buffer).trim().to_string();
    }
    let version = ctru::os::firm_version();
    format!("{}.{}", version.major(), version.minor())
}

pub(super) fn twl_space() -> Option<Space> {
    let mut info = AM_TWLPartitionInfo::default();
    // SAFETY: the pointer is to a live local.
    (unsafe { AM_GetTWLPartitionInfo(&raw mut info) } >= 0)
        .then_some(Space { free: info.titlesFreeSpace, total: info.titlesCapacity })
}

pub fn battery(has_mcu: bool) -> Battery {
    let mut level: u8 = 0;
    let mut charging: u8 = 0;
    // SAFETY: the pointer is to a live local.
    let is_charging = unsafe { PTMU_GetBatteryChargeState(&raw mut charging) } >= 0 && charging != 0;
    // SAFETY: the pointer is to a live local.
    let is_read = has_mcu && unsafe { MCUHWC_GetBatteryLevel(&raw mut level) } >= 0;
    let level = if is_read { Some(level.min(100)) } else { ptm_level() };
    Battery { level, is_charging }
}

/// The level ptm:u reports, in its coarser steps.
fn ptm_level() -> Option<u8> {
    let mut level: u8 = 0;
    // SAFETY: the pointer is to a live local.
    (unsafe { PTMU_GetBatteryLevel(&raw mut level) } >= 0)
        .then(|| (level.min(PTM_LEVEL_STEPS) * PTM_STEP_PERCENT).max(1))
}

/// The battery's heat in degrees Celsius, from the MCU.
pub(super) fn battery_heat(has_mcu: bool) -> Option<i8> {
    let mut heat = 0i8;
    // SAFETY: the pointer is to a live local.
    (has_mcu && unsafe { MCUHWC_GetBatteryPcbTemperature(&raw mut heat) } >= 0).then_some(heat)
}

/// Shell state from ptm:u; none when the call fails.
pub(super) fn read_lid_open() -> Option<bool> {
    let mut state: u8 = 0;
    // SAFETY: the pointer is to a live local.
    (unsafe { PTMU_GetShellState(&raw mut state) } >= 0).then_some(state != 0)
}

/// Open unless ptm:u says closed.
pub(super) fn is_lid_open() -> bool {
    read_lid_open().unwrap_or(true)
}

/// Schedules background lid checks without blocking frames.
pub struct Lid {
    /// None checks at the next look.
    next: Option<Instant>,
}

impl Lid {
    pub const fn new() -> Lid {
        Lid { next: None }
    }

    /// True when a background lid check is due.
    pub fn is_due(&mut self, now: Instant) -> bool {
        let due = self.next.is_none_or(|next| now >= next);
        if due {
            self.next = Some(now + LID_EVERY);
        }
        due
    }

    /// The next look schedules a lid check.
    pub fn refresh(&mut self) {
        self.next = None;
    }

    /// Delays the next background check after a synchronous read.
    pub fn note_checked(&mut self, now: Instant) {
        self.next = Some(now + LID_EVERY);
    }
}

/// Date and time patterns for the console's region.
pub fn default_formats(region: Option<u8>) -> Formats {
    let region = region.unwrap_or(CFG_REGION_USA);
    let language = config_byte(CFGU_GetSystemLanguage).map_or(CFG_LANGUAGE_EN, |byte| byte as CFG_Language);
    match (region, language) {
        (_, CFG_LANGUAGE_DE | CFG_LANGUAGE_RU) => {
            Formats { date: DateFormat::DayMonthYearDotted, time: TimeFormat::TwentyFourHour }
        }
        (_, CFG_LANGUAGE_JP | CFG_LANGUAGE_ZH | CFG_LANGUAGE_KO | CFG_LANGUAGE_TW) => {
            Formats { date: DateFormat::YearMonthDay, time: TimeFormat::TwentyFourHour }
        }
        (CFG_REGION_USA, _) => Formats { date: DateFormat::MonthDayYear, time: TimeFormat::TwelveHour },
        _ => Formats { date: DateFormat::DayMonthYear, time: TimeFormat::TwentyFourHour },
    }
}

/// One value Luma3DS reports; none on other kernels.
fn luma_info(parameter: i32) -> Option<u32> {
    let mut value: i64 = 0;
    // SAFETY: the pointer is to a live local.
    (unsafe { svcGetSystemInfo(&raw mut value, LUMA_INFO, parameter) } >= 0).then_some(value as u32)
}

/// Luma3DS's version, commit and settings storage, when it runs.
pub fn luma() -> Option<Luma> {
    let mut luma = Luma::decode(luma_info(LUMA_VERSION)?, luma_info(LUMA_COMMIT));
    luma.uses_sd = luma_info(LUMA_SD_MODE).map(|mode| mode != 0);
    Some(luma)
}

/// True under old hax; Luma's loader chainloads a `.3dsx` instead.
pub fn relaunches() -> bool {
    // SAFETY: reads the launch flags; takes nothing.
    let flags = unsafe { envGetSystemRunFlags() };
    flags & u32::from(RUNFLAG_APTREINIT) != 0
}
