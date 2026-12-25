//! Debug readings.

use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use ctru::os::{self, Version};
use ctru::prelude::{Hid, KeyPad};
use ctru_sys::{
    AM_GetDeviceId, AM_GetTicketCount, AM_GetTitleCount, ARCHIVE_NAND_TWL_FS, CARD_TWL, CFG_GetConfigInfoBlk8,
    CFGI_GetLocalFriendCodeSeed, CFGI_SecureInfoGetSerialNumber, CFGU_GetConfigInfoBlk2, CFGU_GetSystemLanguage,
    CFGU_GetSystemModel, CFGU_SecureInfoGetRegion, FS_OPEN_READ, FSFILE_Close, FSFILE_GetSize, FSFILE_Read,
    FSUSER_GetNandCid, FSUSER_GetSdmcCid, FSUSER_IsSdmcDetected, FSUSER_OpenFileDirectly, GSPGPU_ReadHWRegs,
    GSPLCD_GetVendors, HIDUSER_GetSoundVolume, Handle, MCUHWC_GetBatteryVoltage, MCUHWC_GetFwVerHigh,
    MCUHWC_GetFwVerLow, MCUHWC_ReadRegister, MEDIATYPE_NAND, MEDIATYPE_SD, NETOPT_MAC_ADDRESS, PTMU_GetAdapterState,
    SOCU_GetNetworkOpt, SYSTEM_MEDIATYPE_CTR_NAND, SYSTEM_MEDIATYPE_SD, SYSTEM_MEDIATYPE_TWL_NAND,
    SYSTEM_MEDIATYPE_TWL_PHOTO, circlePosition, irrstCstickRead,
};
use server::diag as text;
use server::platform::Space;
use server::{bytes, region};

use super::fs::{archive_resource, archive_space, ascii_path, empty_path};
use super::info::{battery_heat, config_byte, text_until_nul};
use super::motion;
use super::power::with_lcd;
use super::wifi::CONFIG_LEVEL;
use super::{Plat, battery, buttons, card, wifi_bars};

use ui::Label;
use ui::lang::capitalized;
use ui::model::{Facts, Pair, Table, TableRow};

use crate::language;
use crate::platform::{Battery, Fact, Fixed, Known, PadReading, Panels, Section, Slow, Task};

/// The MCU's state block.
const MCU_STATE_REGISTER: u8 = 0x7F;
const MCU_STATE_BYTES: usize = 19;
/// The state byte whose bit clears while HOME is down.
const MCU_HOME_BYTE: usize = 18;
const MCU_HOME_UP: u8 = 1 << 1;
const MCU_PMIC_VENDOR_BYTE: usize = 1;
const MCU_BATTERY_VENDOR_BYTE: usize = 2;
/// Frames of the button test between two readings.
const PAD_FRAMES: u32 = 6;
/// The MCU adds this to its major version.
const MCU_MAJOR_OFFSET: u8 = 0x10;
const VOLTS_PER_STEP: f32 = 5.0 / 256.0;
/// Decimals a battery voltage shows.
const VOLTS_PLACES: usize = 2;
/// The volume wheel's top step.
const VOLUME_STEPS: u8 = 63;
/// The longest DSi log read.
const TWL_TEXT_MAX_BYTES: u64 = 0x10000;
const CID_BYTES: usize = 16;
const SERIAL_BYTES: usize = 16;
const MAC_BYTES: usize = 6;
/// ECS device IDs set this above the device ID.
const ECS_DEVICE_ID_HIGH: u64 = 4 << 32;
/// Config blocks: sound output, backlight and power saving.
const SOUND_OUTPUT_BLOCK: u32 = 0x0007_0001;
const BACKLIGHT_BLOCK: u32 = 0x0005_0009;
const POWER_SAVING_BLOCK: u32 = 0x0005_0001;
/// The backlight block's auto-brightness byte.
const AUTO_BRIGHTNESS_BYTE: usize = 4;
/// The top screen's backlight register.
const TOP_BACKLIGHT_REGISTER: u32 = 0x20_2240;

fn fact(label: Label, value: impl Into<String>) -> Fact {
    Fact { label, value: value.into(), is_identifier: false }
}

fn identifier_fact(label: Label, value: Option<String>) -> Fact {
    Fact { label, value: dash(value), is_identifier: true }
}

fn dashed() -> String {
    language::UNKNOWN.into()
}

fn dash(value: Option<String>) -> String {
    value.unwrap_or_else(dashed)
}

fn word(is_on: bool, yes: Label, no: Label) -> String {
    capitalized(language::text(if is_on { yes } else { no }))
}

/// A configuration block of `N` bytes.
fn block<const N: usize>(id: u32, is_system: bool) -> Option<[u8; N]> {
    let mut data = [0u8; N];
    let out = data.as_mut_ptr().cast();
    let code = if is_system {
        // SAFETY: `out` has room for the `N` bytes asked for.
        unsafe { CFG_GetConfigInfoBlk8(N as u32, id, out) }
    } else {
        // SAFETY: `out` has room for the `N` bytes asked for.
        unsafe { CFGU_GetConfigInfoBlk2(N as u32, id, out) }
    };
    (code >= 0).then_some(data)
}

fn mcu_state() -> Option<[u8; MCU_STATE_BYTES]> {
    let mut state = [0u8; MCU_STATE_BYTES];
    // SAFETY: `state` has room for the `state.len()` bytes asked for.
    (unsafe { MCUHWC_ReadRegister(MCU_STATE_REGISTER, state.as_mut_ptr().cast(), state.len() as u32) } >= 0)
        .then_some(state)
}

/// A text file on the DSi part of system memory.
fn twl_text(path: &CStr) -> Option<String> {
    let mut h: Handle = 0;
    let (archive, file) = (empty_path(), ascii_path(path));
    // SAFETY: a live handle slot; both paths outlive the call.
    if unsafe { FSUSER_OpenFileDirectly(&raw mut h, ARCHIVE_NAND_TWL_FS, archive, file, u32::from(FS_OPEN_READ), 0) }
        < 0
    {
        return None;
    }
    let (mut size, mut n) = (0u64, 0u32);
    let mut text = Vec::new();
    // SAFETY: an open file and a live local.
    if unsafe { FSFILE_GetSize(h, &raw mut size) } >= 0 {
        text.resize(size.min(TWL_TEXT_MAX_BYTES) as usize, 0u8);
        // SAFETY: an open file and `text.len()` bytes of room.
        if unsafe { FSFILE_Read(h, &raw mut n, 0, text.as_mut_ptr().cast(), text.len() as u32) } < 0 {
            n = 0;
        }
        text.truncate(n as usize);
    }
    // SAFETY: closes the file opened above, once.
    let _ = unsafe { FSFILE_Close(h) };
    (!text.is_empty()).then(|| String::from_utf8_lossy(&text).into_owned())
}

fn slider() -> u8 {
    (os::current_3d_slider_state() * 100.0).round().clamp(0.0, 100.0) as u8
}

/// The kernel's packed form, which `text::version` reads.
fn version_word(version: Version) -> u32 {
    u32::from_be_bytes([version.major(), version.minor(), version.revision(), 0])
}

/// The volume wheel as percent.
fn volume() -> Option<u8> {
    let mut value = 0u8;
    let percent = |step: u8| (u32::from(step.min(VOLUME_STEPS)) * 100 / u32::from(VOLUME_STEPS)) as u8;
    // SAFETY: the pointer is to a live local.
    (unsafe { HIDUSER_GetSoundVolume(&raw mut value) } >= 0).then(|| percent(value))
}

/// HOME and the volume, for the button test.
static IS_HOME_HELD: AtomicBool = AtomicBool::new(false);
static VOLUME: AtomicU8 = AtomicU8::new(0);

/// Reads what the button test cannot see in shared memory.
pub(super) fn read_pad(has_mcu: bool) {
    let is_home_held = has_mcu && mcu_state().is_some_and(|state| state[MCU_HOME_BYTE] & MCU_HOME_UP == 0);
    IS_HOME_HELD.store(is_home_held, Ordering::Relaxed);
    VOLUME.store(volume().unwrap_or(0), Ordering::Relaxed);
}

/// Dashes, until the readings arrive.
pub fn unread_slow() -> Slow {
    slow_of(dashed(), dashed(), dashed(), |_| None)
}

pub fn read_slow() -> Slow {
    let titles = |media| {
        let mut n = 0u32;
        // SAFETY: the pointer is to a live local.
        (unsafe { AM_GetTitleCount(media, &raw mut n) } >= 0).then_some(n)
    };
    let titles = match (titles(MEDIATYPE_SD), titles(MEDIATYPE_NAND)) {
        (Some(sd), Some(nand)) => language::fill(
            Label::DiagTitleCounts,
            &[&language::count(u64::from(sd)), &language::count(u64::from(nand))],
        ),
        _ => dashed(),
    };
    let mut tickets = 0u32;
    // SAFETY: the pointer is to a live local.
    let tickets = (unsafe { AM_GetTicketCount(&raw mut tickets) } >= 0).then(|| language::count(u64::from(tickets)));
    let cluster = archive_resource(SYSTEM_MEDIATYPE_SD).map(|resource| u64::from(resource.clusterSize));
    let cluster = cluster.map_or_else(|_| dashed(), language::size);
    slow_of(titles, dash(tickets), cluster, |media| archive_space(media).ok())
}

fn slow_of(titles: String, tickets: String, cluster: String, space: impl Fn(u8) -> Option<Space>) -> Slow {
    let head = [Label::DiagFree, Label::DiagUsed, Label::DiagTotal].map(language::string).to_vec();
    let row = |&(label, media): &(Label, u8)| {
        let cells = match space(media) {
            Some(space) => [space.free, space.total.saturating_sub(space.free), space.total].map(language::size),
            None => [dashed(), dashed(), dashed()],
        };
        TableRow { name: language::string(label), cells: cells.to_vec() }
    };
    let storage = Table { head, rows: STORAGE_ROWS.iter().map(row).collect() };
    Slow { titles, tickets, cluster: fact(Label::DiagSdCluster, cluster), storage }
}

/// The storage table's rows, with their media.
const STORAGE_ROWS: [(Label, u8); 4] = [
    (Label::DiagSdCard, SYSTEM_MEDIATYPE_SD),
    (Label::DiagCtrNand, SYSTEM_MEDIATYPE_CTR_NAND),
    (Label::DiagTwlNand, SYSTEM_MEDIATYPE_TWL_NAND),
    (Label::DiagTwlPhoto, SYSTEM_MEDIATYPE_TWL_PHOTO),
];

fn misc_facts(fixed: &Fixed, slow: &Slow, ip: &str) -> Vec<Fact> {
    let bars = wifi_bars();
    vec![
        fact(Label::DiagManufactured, fixed.made.clone()),
        fact(Label::DiagTitles, slow.titles.clone()),
        fact(Label::DiagTickets, slow.tickets.clone()),
        fact(Label::DiagWiFiSignal, language::fill(Label::DiagWifiBars, &[&bars.to_string()])),
        fact(Label::DiagAddress, if ip.is_empty() { dashed() } else { ip.to_string() }),
    ]
}

/// The panel types; old models only ever had TN screens.
fn panels(is_new_3ds: bool) -> Panels {
    if !is_new_3ds {
        return Panels { upper: "TN", lower: "TN" };
    }
    let unknown = Panels { upper: language::UNKNOWN, lower: language::UNKNOWN };
    let mut vendors = 0u8;
    // SAFETY: the open session and a live local.
    match with_lcd(|| unsafe { GSPLCD_GetVendors(&raw mut vendors) }) {
        Ok(code) if code >= 0 => Panels { upper: text::panel(vendors >> 4), lower: text::panel(vendors & 0xF) },
        _ => unknown,
    }
}

/// Values needed to build the one-time diagnostics rows.
#[derive(Default)]
struct FixedValues {
    kernel_version: Option<String>,
    firm_version: Option<String>,
    system_version: Option<String>,
    initial: Option<String>,
    sd: Option<String>,
    nand: Option<String>,
    device: Option<u32>,
    model: Option<String>,
    region: Option<String>,
    language: Option<String>,
    mac: Option<String>,
    serial: Option<String>,
    seed: Option<String>,
    panels: Option<Panels>,
    sound: Option<String>,
    made: Option<String>,
    mcu: Option<String>,
    pmic_vendor: Option<String>,
    battery_vendor: Option<String>,
}

fn fixed_of(values: FixedValues) -> Fixed {
    let kernel = vec![
        fact(Label::DiagKernelVersion, dash(values.kernel_version)),
        fact(Label::DiagFirmVersion, dash(values.firm_version)),
        fact(Label::DiagSystemVersion, dash(values.system_version)),
        fact(Label::DiagInitialVersion, dash(values.initial)),
        identifier_fact(Label::DiagSdCid, values.sd),
        identifier_fact(Label::DiagNandCid, values.nand),
        identifier_fact(Label::DiagDeviceId, values.device.map(|id| id.to_string())),
    ];
    let ecs = values.device.map(|id| (u64::from(id) | ECS_DEVICE_ID_HIGH).to_string());
    let system = vec![
        fact(Label::DiagModel, dash(values.model)),
        fact(Label::DiagRegion, dash(values.region)),
        fact(Label::DiagLanguage, dash(values.language)),
        identifier_fact(Label::DiagMacAddress, values.mac),
        identifier_fact(Label::DiagSerialNumber, values.serial),
        identifier_fact(Label::DiagEcsDeviceId, ecs),
        identifier_fact(Label::DiagFriendCodeSeed, values.seed),
    ];
    let panels = values.panels.unwrap_or(Panels { upper: language::UNKNOWN, lower: language::UNKNOWN });
    Fixed {
        kernel,
        system,
        panels,
        sound: dash(values.sound),
        made: dash(values.made),
        mcu: dash(values.mcu),
        pmic_vendor: dash(values.pmic_vendor),
        battery_vendor: dash(values.battery_vendor),
    }
}

/// Dashes, until the one-time readings arrive.
pub fn unread_fixed() -> Fixed {
    fixed_of(FixedValues::default())
}

impl Plat {
    /// The controls right now, for the button test.
    pub fn sample(&self, hid: &Hid) -> PadReading {
        static FRAME: AtomicU32 = AtomicU32::new(0);
        if FRAME.fetch_add(1, Ordering::Relaxed).is_multiple_of(PAD_FRAMES) {
            self.standing.order(Task::Pad);
        }
        let held = hid.keys_held();
        let mut stick = circlePosition::default();
        // SAFETY: the pointer is to a live local.
        unsafe { irrstCstickRead(&raw mut stick) };
        PadReading {
            held: buttons(held),
            down: buttons(hid.keys_down()),
            circle: hid.circlepad_position(),
            stick: (stick.dx, stick.dy),
            touch: held.contains(KeyPad::TOUCH).then(|| hid.touch_position()),
            slider: slider(),
            volume: VOLUME.load(Ordering::Relaxed),
            is_home_held: IS_HOME_HELD.load(Ordering::Relaxed),
            motion: motion::read(),
        }
    }

    pub fn fixed(&self) -> Fixed {
        let mut cid = [0u8; CID_BYTES];
        let room = cid.len() as u32;
        // SAFETY: `cid` holds `room` bytes.
        let sd = (unsafe { FSUSER_GetSdmcCid(cid.as_mut_ptr(), room) } >= 0).then(|| bytes::hex(&cid));
        // SAFETY: `cid` holds `room` bytes.
        let nand = (unsafe { FSUSER_GetNandCid(cid.as_mut_ptr(), room) } >= 0).then(|| bytes::hex(&cid));
        let (mut inner, mut device) = (0i32, 0u32);
        // SAFETY: both pointers are to live locals.
        let device = (unsafe { AM_GetDeviceId(&raw mut inner, &raw mut device) } >= 0).then_some(device);
        let initial = twl_text(c"/sys/log/product.log").and_then(|log| text::initial_version(&log));
        let model = match config_byte(CFGU_GetSystemModel) {
            Some(model) => {
                language::fill(Label::DetailPair, &[language::text(self.model), &text::name(&text::MODELS, model)])
            }
            None => language::text(self.model).to_string(),
        };
        let named = |list: &[&str], value: Option<u8>| value.map_or_else(dashed, |value| text::name(list, value));
        let worded = |list: &[Label], value: Option<u8>| {
            value.map_or_else(dashed, |value| text::word(list, value, language::current()))
        };
        let (mut mac, mut len) = ([0u8; MAC_BYTES], MAC_BYTES as libc::socklen_t);
        // SAFETY: `mac` holds `len` bytes; `len` is live.
        let mac =
            (unsafe { SOCU_GetNetworkOpt(CONFIG_LEVEL, NETOPT_MAC_ADDRESS, mac.as_mut_ptr().cast(), &raw mut len) }
                == 0)
                .then(|| mac.map(|byte| format!("{byte:02X}")).join(":"));
        let mut serial = [0u8; SERIAL_BYTES];
        // SAFETY: `serial` has room for the serial and its NUL.
        let serial = (unsafe { CFGI_SecureInfoGetSerialNumber(serial.as_mut_ptr()) } >= 0).then(|| {
            let text: String = text_until_nul(&serial).chars().filter(char::is_ascii_alphanumeric).collect();
            format!("{text} {}", text::check_digit(&text))
        });
        let mut seed = 0u64;
        // SAFETY: the pointer is to a live local.
        let seed = (unsafe { CFGI_GetLocalFriendCodeSeed(&raw mut seed) } >= 0).then(|| format!("{seed:010X}"));
        let state = if self.has_mcu { mcu_state() } else { None };
        let (mut high, mut low) = (0u8, 0u8);
        // SAFETY: the pointer is to a live local.
        let has_high = self.has_mcu && unsafe { MCUHWC_GetFwVerHigh(&raw mut high) } >= 0;
        // SAFETY: the pointer is to a live local.
        let firmware = has_high && unsafe { MCUHWC_GetFwVerLow(&raw mut low) } >= 0;
        let code = |at: usize| state.map(|bytes| format!("{:x}", bytes[at]));
        fixed_of(FixedValues {
            kernel_version: Some(text::version(version_word(os::kernel_version()))),
            firm_version: Some(text::version(version_word(os::firm_version()))),
            system_version: Some(self.firmware.clone()),
            initial,
            sd,
            nand,
            device,
            model: Some(model),
            region: Some(named(&region::CODES, config_byte(CFGU_SecureInfoGetRegion))),
            language: Some(worded(&text::LANGUAGES, config_byte(CFGU_GetSystemLanguage))),
            mac,
            serial,
            seed,
            panels: Some(panels(self.is_new_3ds)),
            sound: Some(worded(&text::SOUND, block::<1>(SOUND_OUTPUT_BLOCK, false).map(|bytes| bytes[0]))),
            made: twl_text(c"/sys/log/inspect.log").and_then(|log| text::made(&log)),
            mcu: firmware.then(|| format!("{}.{}", high.wrapping_sub(MCU_MAJOR_OFFSET), low)),
            pmic_vendor: code(MCU_PMIC_VENDOR_BYTE),
            battery_vendor: code(MCU_BATTERY_VENDOR_BYTE),
        })
    }

    /// One page of facts; identifiers only when `shows_ids` is set.
    pub fn facts(&self, fixed: &Fixed, slow: &Slow, section: Section, shows_ids: bool, known: &Known) -> Facts {
        let live;
        let rows: &[Fact] = match section {
            Section::Kernel => &fixed.kernel,
            Section::System => &fixed.system,
            Section::Battery => {
                live = self.battery_facts(fixed, known.use_rate);
                &live
            }
            Section::Hardware => {
                live = self.hardware_facts(fixed);
                &live
            }
            Section::Storage => std::slice::from_ref(&slow.cluster),
            Section::Misc => {
                live = misc_facts(fixed, slow, known.ip);
                &live
            }
        };
        let shown = |fact: &Fact| {
            if fact.is_identifier && !shows_ids { language::string(Label::DiagHidden) } else { fact.value.clone() }
        };
        Facts {
            title: language::string(section.label()),
            rows: rows.iter().map(|fact| Pair::new(language::string(fact.label), shown(fact))).collect(),
            table: (section == Section::Storage).then(|| slow.storage.clone()),
        }
    }

    fn battery_facts(&self, fixed: &Fixed, use_rate: &str) -> Vec<Fact> {
        let Battery { level, is_charging } = battery(self.has_mcu);
        let (mut volts, mut plugged) = (0u8, false);
        // SAFETY: the pointer is to a live local.
        let volts = (self.has_mcu && unsafe { MCUHWC_GetBatteryVoltage(&raw mut volts) } >= 0)
            .then(|| f64::from(f32::from(volts) * VOLTS_PER_STEP))
            .map(|volts| language::fill(Label::DiagVolts, &[&language::decimal(volts, VOLTS_PLACES)]));
        let heat = battery_heat(self.has_mcu).map(|heat| language::fill(Label::DiagCelsius, &[&heat.to_string()]));
        // SAFETY: the pointer is to a live local.
        let plugged = (unsafe { PTMU_GetAdapterState(&raw mut plugged) } >= 0)
            .then(|| word(plugged, Label::DiagConnected, Label::DiagDisconnected));
        vec![
            fact(
                Label::DiagLevel,
                level.map_or_else(dashed, |percent| language::fill(Label::PercentSmall, &[&percent.to_string()])),
            ),
            fact(Label::DiagCharging, word(is_charging, Label::DiagYes, Label::DiagNo)),
            fact(Label::DiagVoltage, dash(volts)),
            fact(Label::DiagTemperature, dash(heat)),
            fact(Label::DiagUseRate, use_rate),
            fact(Label::DiagAdapter, dash(plugged)),
            fact(Label::DiagMcuFirmware, fixed.mcu.clone()),
            fact(Label::DiagPmicVendor, fixed.pmic_vendor.clone()),
            fact(Label::DiagBatteryVendor, fixed.battery_vendor.clone()),
        ]
    }

    fn hardware_facts(&self, fixed: &Fixed) -> Vec<Fact> {
        let (mut sd, mut light) = (false, 0u32);
        let card = match card::inserted() {
            None => dashed(),
            Some(false) => language::string(Label::DiagEmpty),
            Some(true) if card::kind() == Some(CARD_TWL) => language::string(Label::DiagDsCard),
            Some(true) => language::string(Label::Diag3dsCard),
        };
        // SAFETY: the pointer is to a live local.
        let sd = (unsafe { FSUSER_IsSdmcDetected(&raw mut sd) } >= 0)
            .then(|| word(sd, Label::DiagInserted, Label::DiagEmpty));
        let room = size_of_val(&light) as u8;
        // SAFETY: `light` is live and `room` bytes long.
        let light = (unsafe { GSPGPU_ReadHWRegs(TOP_BACKLIGHT_REGISTER, &raw mut light, room) } >= 0).then(|| {
            let auto = block::<8>(BACKLIGHT_BLOCK, true).filter(|_| self.is_new_3ds);
            match auto {
                Some(bytes) => language::fill(
                    if bytes[AUTO_BRIGHTNESS_BYTE] != 0 {
                        Label::DiagBrightnessAuto
                    } else {
                        Label::DiagBrightnessManual
                    },
                    &[&light.to_string()],
                ),
                None => light.to_string(),
            }
        });
        let saving =
            block::<2>(POWER_SAVING_BLOCK, true).map(|bytes| word(bytes[0] != 0, Label::ValueOn, Label::ValueOff));
        vec![
            fact(Label::DiagUpperScreen, fixed.panels.upper),
            fact(Label::DiagLowerScreen, fixed.panels.lower),
            fact(Label::DiagHeadphones, word(os::is_headset_connected(), Label::DiagConnected, Label::DiagNone)),
            fact(Label::DiagGameCard, card),
            fact(Label::DiagSdCard, dash(sd)),
            fact(Label::DiagSoundOutput, fixed.sound.clone()),
            fact(Label::DiagBrightness, dash(light)),
            fact(Label::DiagPowerSaving, dash(saving)),
            fact(Label::Diag3dSlider, language::fill(Label::PercentSmall, &[&slider().to_string()])),
            fact(
                Label::DiagVolume,
                volume().map_or_else(dashed, |value| language::fill(Label::PercentSmall, &[&value.to_string()])),
            ),
        ]
    }
}
