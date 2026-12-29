//! System table, runner labels, detection cache, and notes for Games.

use std::borrow::Cow;

use server::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use server::emu::{
    Achievements, ConsoleModel, GlobalDefault, InstallMode, Plan, StandaloneEmu, Support, default_plan, detect,
    fallback_retroarch_core,
};
use server::retroarch::Core;
use ui::Label;

use crate::app::App;
use crate::language;

/// Global install modes offered in picker order.
pub(super) const MODES: [GlobalDefault; 3] =
    [GlobalDefault::HomeIcon, GlobalDefault::RomFolder, GlobalDefault::SharedCoreIcon];

/// Hardware suitability of one RetroArch core on Old 3DS.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Old3dsTier {
    Good,
    Slow,
    NewOnly,
}

/// One RetroArch core entry with Old 3DS compatibility tier.
#[derive(Clone, Copy)]
pub(super) struct CoreSpec {
    pub key: &'static str,
    pub old_3ds: Old3dsTier,
}

const fn core(key: &'static str, old_3ds: Old3dsTier) -> CoreSpec {
    CoreSpec { key, old_3ds }
}

/// Display name of one emulated system row.
#[derive(Clone, Copy)]
pub(super) enum SystemName {
    Single(Label),
    Pair(Label, Label),
}

impl SystemName {
    pub fn text(self) -> String {
        match self {
            SystemName::Single(label) => language::string(label),
            SystemName::Pair(first, second) => {
                language::fill(Label::EmuSysPair, &[language::text(first), language::text(second)])
            }
        }
    }
}

/// One key emulated system row in `Settings > Games`.
pub(super) struct SystemSpec {
    pub name: SystemName,
    pub keys: &'static [&'static str],
    pub cores: &'static [CoreSpec],
    pub standalones: &'static [StandaloneEmu],
}

/// Curated emulated systems exposed in `Settings > Games`.
pub(super) const SYSTEMS: [SystemSpec; 10] = [
    SystemSpec {
        name: SystemName::Single(Label::EmuSysGbGbc),
        keys: &["gb", "gbc"],
        cores: &[
            core("gambatte", Old3dsTier::Good),
            core("gearboy", Old3dsTier::Good),
            core("tgbdual", Old3dsTier::Good),
        ],
        standalones: &[StandaloneEmu::GameYob, StandaloneEmu::Mgba],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysNes),
        keys: &["nes"],
        cores: &[
            core("fceumm", Old3dsTier::Slow),
            core("quicknes", Old3dsTier::Good),
            core("nestopia", Old3dsTier::Slow),
        ],
        standalones: &[StandaloneEmu::VirtuaNes],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysSnes),
        keys: &["snes"],
        cores: &[
            core("snes9x2010", Old3dsTier::NewOnly),
            core("snes9x2005_plus", Old3dsTier::NewOnly),
            core("snes9x2005", Old3dsTier::Slow),
            core("snes9x2002", Old3dsTier::Slow),
        ],
        standalones: &[StandaloneEmu::Snes9x3ds],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysMd),
        keys: &["md"],
        cores: &[core("genesis_plus_gx", Old3dsTier::Slow), core("picodrive", Old3dsTier::Good)],
        standalones: &[StandaloneEmu::PicoDrive3ds],
    },
    SystemSpec {
        name: SystemName::Pair(Label::SystemSms, Label::FormGg),
        keys: &["sms", "gg"],
        cores: &[
            core("genesis_plus_gx", Old3dsTier::Slow),
            core("picodrive", Old3dsTier::Good),
            core("smsplus", Old3dsTier::Good),
        ],
        standalones: &[],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysPce),
        keys: &["pce"],
        cores: &[core("mednafen_pce_fast", Old3dsTier::Slow)],
        standalones: &[StandaloneEmu::TemperPce],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysVb),
        keys: &["vb"],
        cores: &[core("mednafen_vb", Old3dsTier::Slow)],
        standalones: &[StandaloneEmu::RedViper],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysPsx),
        keys: &["psx"],
        cores: &[core("pcsx_rearmed", Old3dsTier::NewOnly)],
        standalones: &[],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysN64),
        keys: &["n64"],
        cores: &[],
        standalones: &[StandaloneEmu::DaedalusX64],
    },
    SystemSpec {
        name: SystemName::Single(Label::EmuSysArcade),
        keys: &["arcade"],
        cores: &[core("fbneo", Old3dsTier::NewOnly)],
        standalones: &[],
    },
];

/// Picker choice for one system override row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SystemChoice {
    Auto,
    Standalone(StandaloneEmu),
    Core(&'static str),
    RomFolder,
    Off,
}

/// Combined override state across every key of a `SystemSpec`.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum RowOverride {
    Unified(SystemOverride),
    Mixed,
}

pub(super) fn row_override(spec: &SystemSpec, prefs: &Prefs) -> RowOverride {
    let first = prefs.system(spec.keys[0]);
    if spec.keys[1..].iter().all(|key| prefs.system(key) == first) {
        RowOverride::Unified(first)
    } else {
        RowOverride::Mixed
    }
}

/// Non-blocking cache of installed standalone emulators as a bitmask.
#[derive(Default)]
pub(super) struct DetectedCache {
    stamp: Option<u32>,
    mask: Option<u8>,
}

impl DetectedCache {
    #[optimize(size)]
    pub fn prepare(&mut self, app: &App) {
        if !app.plat.knows_titles() {
            self.stamp = None;
            self.mask = None;
            return;
        }
        let stamp = app.plat.titles_stamp();
        if self.stamp == Some(stamp) {
            return;
        }
        let bits = app.plat.with_known_titles_now(|titles, _| {
            let mut mask = 0u8;
            for (index, emu) in StandaloneEmu::ALL.into_iter().enumerate() {
                if detect::installed(titles, emu).is_some() {
                    mask |= 1 << index;
                }
            }
            mask
        });
        if let Some(mask) = bits {
            self.stamp = Some(stamp);
            self.mask = Some(mask);
        }
    }

    pub fn status(&self, emu: StandaloneEmu) -> Option<bool> {
        let index = StandaloneEmu::ALL.iter().position(|known| *known == emu)?;
        self.mask.map(|bits| (bits & (1 << index)) != 0)
    }

    pub fn names(&self) -> Option<Vec<&'static str>> {
        self.mask.map(|bits| {
            StandaloneEmu::ALL
                .into_iter()
                .enumerate()
                .filter(|(index, _)| (bits & (1 << index)) != 0)
                .map(|(_, emu)| standalone_name(emu))
                .collect()
        })
    }
}

/// Display labels for each global mode: picker, row, card.
const MODE_LABELS: [(GlobalDefault, Label, Label, Label); 3] = [
    (GlobalDefault::HomeIcon, Label::EmuModeHomeIcons, Label::EmuModeHomeIconsRow, Label::EmuModeHomeIconsCard),
    (GlobalDefault::RomFolder, Label::EmuModeRomFolders, Label::EmuModeRomFoldersRow, Label::EmuModeRomFoldersCard),
    (
        GlobalDefault::SharedCoreIcon,
        Label::EmuModeSharedCore,
        Label::EmuModeSharedCoreRow,
        Label::EmuModeSharedCoreCard,
    ),
];

/// Display label for each standalone emulator in `StandaloneEmu::ALL` order.
const STANDALONE_LABELS: [Option<Label>; 8] = [
    Some(Label::EmuAppRedViper),
    Some(Label::EmuAppSnes9x3ds),
    Some(Label::EmuAppTemperPce),
    Some(Label::EmuAppVirtuaNes),
    Some(Label::EmuAppPicodrive3ds),
    Some(Label::EmuAppGameyob),
    None,
    Some(Label::EmuAppDaedalusx64),
];

const _: () = assert!(StandaloneEmu::ALL.len() == STANDALONE_LABELS.len() && StandaloneEmu::ALL.len() <= 8);

pub(super) fn standalone_name(emu: StandaloneEmu) -> &'static str {
    let index = StandaloneEmu::ALL.iter().position(|known| *known == emu).unwrap_or(0);
    match STANDALONE_LABELS[index] {
        Some(label) => language::text(label),
        None => Core::by_key("mgba").map_or("", |core| core.short),
    }
}

pub(super) fn core_name(key: &str) -> Cow<'static, str> {
    match key {
        "pcsx_rearmed" => Cow::Borrowed(language::text(Label::EmuCorePcsxRearmed)),
        "fbneo" => Cow::Borrowed(language::text(Label::EmuCoreFbneo)),
        _ => Core::by_key(key).map_or_else(|| Cow::Owned(key.to_string()), |core| Cow::Borrowed(core.short)),
    }
}

pub(super) fn core_old3ds_tier(spec: &SystemSpec, key: &str) -> Option<Old3dsTier> {
    spec.cores.iter().find(|entry| entry.key == key).map(|entry| entry.old_3ds)
}

pub(super) fn plan_runner(plan: &Plan) -> Cow<'static, str> {
    match plan.mode {
        InstallMode::Standalone(emu) => Cow::Borrowed(standalone_name(emu)),
        InstallMode::Off => Cow::Borrowed(language::text(Label::EmuValueOff)),
        InstallMode::HomeIcon | InstallMode::SharedCoreIcon | InstallMode::RomFolder => {
            plan.core_key().map_or_else(|| Cow::Borrowed(language::text(Label::EmuValueAuto)), core_name)
        }
    }
}

fn mode_labels(mode: GlobalDefault) -> (Label, Label, Label) {
    MODE_LABELS
        .iter()
        .find(|entry| entry.0 == mode)
        .map_or((Label::EmuModeHomeIcons, Label::EmuModeHomeIconsRow, Label::EmuModeHomeIconsCard), |entry| {
            (entry.1, entry.2, entry.3)
        })
}

pub(super) fn mode_row_text(mode: GlobalDefault) -> &'static str {
    language::text(mode_labels(mode).1)
}

pub(super) fn mode_card_text(mode: GlobalDefault) -> &'static str {
    language::text(mode_labels(mode).2)
}

pub(super) fn mode_option_text(mode: GlobalDefault) -> &'static str {
    language::text(mode_labels(mode).0)
}

fn expected_mode(global: GlobalDefault, system_key: &str) -> InstallMode {
    if system_key == "arcade" { InstallMode::RomFolder } else { global.install_mode() }
}

pub(super) fn core_target(global: GlobalDefault, system_key: &str, core: &str) -> LaunchTarget {
    let core = Some(core.to_string());
    match expected_mode(global, system_key) {
        InstallMode::HomeIcon => LaunchTarget::HomeIcon { core },
        InstallMode::SharedCoreIcon => LaunchTarget::SharedCoreIcon { core },
        InstallMode::RomFolder | InstallMode::Standalone(_) | InstallMode::Off => LaunchTarget::RomFolder { core },
    }
}

#[optimize(size)]
pub(super) fn choices_for(spec: &SystemSpec, model: ConsoleModel) -> Vec<SystemChoice> {
    let mut list = vec![SystemChoice::Auto];
    list.extend(spec.standalones.iter().copied().map(SystemChoice::Standalone));
    let before_cores = list.len();
    match model {
        ConsoleModel::New3ds => list.extend(spec.cores.iter().map(|entry| SystemChoice::Core(entry.key))),
        ConsoleModel::Old3ds => {
            for tier in [Old3dsTier::Good, Old3dsTier::Slow] {
                list.extend(
                    spec.cores.iter().filter(|entry| entry.old_3ds == tier).map(|entry| SystemChoice::Core(entry.key)),
                );
            }
        }
    }
    if list.len() > before_cores && spec.keys[0] != "arcade" {
        list.push(SystemChoice::RomFolder);
    }
    list.push(SystemChoice::Off);
    list
}

#[optimize(size)]
pub(super) fn selected_choice(
    choices: &[SystemChoice],
    current: &SystemOverride,
    global: GlobalDefault,
    system_key: &str,
) -> Option<usize> {
    match current {
        SystemOverride::Auto => Some(0),
        SystemOverride::Off => choices.iter().position(|choice| *choice == SystemChoice::Off),
        SystemOverride::Concrete(LaunchTarget::Standalone(emu)) => {
            choices.iter().position(|choice| *choice == SystemChoice::Standalone(*emu))
        }
        SystemOverride::Concrete(LaunchTarget::RomFolder { core: None }) => {
            choices.iter().position(|choice| *choice == SystemChoice::RomFolder)
        }
        SystemOverride::Concrete(
            target @ (LaunchTarget::HomeIcon { core: Some(key) }
            | LaunchTarget::SharedCoreIcon { core: Some(key) }
            | LaunchTarget::RomFolder { core: Some(key) }),
        ) if target.install_mode() == expected_mode(global, system_key) => {
            choices.iter().position(|choice| matches!(choice, SystemChoice::Core(name) if *name == key.as_str()))
        }
        SystemOverride::Concrete(_) => None,
    }
}

pub(super) fn is_supported(spec: &SystemSpec, model: ConsoleModel) -> bool {
    default_plan(spec.keys[0], model, GlobalDefault::HomeIcon)
        .is_some_and(|plan| plan.support != Support::UnsupportedOnOld3ds)
}

#[optimize(size)]
fn resolved_plan(
    system_key: &str,
    current: &SystemOverride,
    global: GlobalDefault,
    model: ConsoleModel,
) -> Option<Plan> {
    let base = default_plan(system_key, model, global)?;
    let plan = match current {
        SystemOverride::Auto => base,
        SystemOverride::Off => Plan { mode: InstallMode::Off, core: None, achievements: Achievements::None, ..base },
        SystemOverride::Concrete(LaunchTarget::Standalone(emu)) => {
            Plan { mode: InstallMode::Standalone(*emu), core: None, achievements: emu.achievements(), ..base }
        }
        SystemOverride::Concrete(
            target @ (LaunchTarget::HomeIcon { core }
            | LaunchTarget::SharedCoreIcon { core }
            | LaunchTarget::RomFolder { core }),
        ) => {
            let core_key = core
                .as_deref()
                .map(|name| Cow::Owned(name.to_string()))
                .or_else(|| fallback_retroarch_core(system_key, model).map(Cow::Borrowed));
            match core_key {
                Some(name) => Plan {
                    mode: target.install_mode(),
                    core: Some(name),
                    achievements: Achievements::HardcoreAndSoftcore,
                    ..base
                },
                None => Plan { mode: InstallMode::Off, core: None, achievements: Achievements::None, ..base },
            }
        }
    };
    Some(plan)
}

#[optimize(size)]
fn system_value_for(system_key: &str, current: &SystemOverride, prefs: &Prefs, model: ConsoleModel) -> String {
    let Some(plan) = resolved_plan(system_key, current, prefs.global, model) else {
        return language::string(Label::EmuValueOff);
    };
    if plan.support == Support::UnsupportedOnOld3ds {
        return String::new();
    }
    match current {
        SystemOverride::Auto => language::fill(Label::EmuValueAutoTag, &[&plan_runner(&plan)]),
        SystemOverride::Off => language::string(Label::EmuValueOff),
        SystemOverride::Concrete(LaunchTarget::RomFolder { core: None }) => {
            language::string(Label::EmuModeRomFoldersRow)
        }
        SystemOverride::Concrete(
            target @ (LaunchTarget::HomeIcon { .. }
            | LaunchTarget::SharedCoreIcon { .. }
            | LaunchTarget::RomFolder { .. }),
        ) if target.install_mode() != expected_mode(prefs.global, system_key) => {
            let label = match target.install_mode() {
                InstallMode::HomeIcon => Label::EmuValueHomeIconCore,
                InstallMode::SharedCoreIcon => Label::EmuValueSharedCore,
                _ => Label::EmuValueRomFolderCore,
            };
            language::fill(label, &[&plan_runner(&plan)])
        }
        SystemOverride::Concrete(_) => plan_runner(&plan).into_owned(),
    }
}

#[optimize(size)]
pub(super) fn system_value(spec: &SystemSpec, prefs: &Prefs, model: ConsoleModel) -> String {
    match row_override(spec, prefs) {
        RowOverride::Mixed => language::string(Label::EmuValueMixed),
        RowOverride::Unified(ref current) => system_value_for(spec.keys[0], current, prefs, model),
    }
}

#[optimize(size)]
pub(super) fn system_note(spec: &SystemSpec, prefs: &Prefs, model: ConsoleModel, detected: &DetectedCache) -> String {
    let current = match row_override(spec, prefs) {
        RowOverride::Mixed => {
            let first = system_value_for(spec.keys[0], &prefs.system(spec.keys[0]), prefs, model);
            let second = system_value_for(spec.keys[1], &prefs.system(spec.keys[1]), prefs, model);
            return language::fill(Label::EmuNoteMixed, &[&first, &second]);
        }
        RowOverride::Unified(current) => current,
    };
    let Some(plan) = resolved_plan(spec.keys[0], &current, prefs.global, model) else {
        return language::string(Label::EmuNoteOff);
    };
    if plan.support == Support::UnsupportedOnOld3ds {
        return language::string(Label::EmuCardUnsupportedOld);
    }
    let primary = match plan.mode {
        InstallMode::Off => Label::EmuNoteOff,
        InstallMode::Standalone(StandaloneEmu::Snes9x3ds) if model == ConsoleModel::Old3ds => Label::EmuNoteSnesOld,
        InstallMode::Standalone(StandaloneEmu::TemperPce) if model == ConsoleModel::Old3ds => Label::EmuNotePceOld,
        InstallMode::Standalone(StandaloneEmu::RedViper) => Label::EmuNoteVb,
        InstallMode::Standalone(StandaloneEmu::DaedalusX64) => Label::EmuNoteN64,
        _ if spec.keys[0] == "arcade" => Label::EmuNoteArcade,
        _ => match plan.achievements {
            Achievements::HardcoreAndSoftcore => Label::EmuNoteRaHardcore,
            Achievements::SoftcoreOnly => Label::EmuNoteRaSoftcore,
            Achievements::None => Label::EmuNoteRaNone,
        },
    };
    let mut parts = Vec::new();
    if model == ConsoleModel::Old3ds
        && let Some(tier) = plan.core_key().and_then(|key| core_old3ds_tier(spec, key))
    {
        match tier {
            Old3dsTier::Slow => parts.push(language::string(Label::EmuNoteSlowOld)),
            Old3dsTier::NewOnly => parts.push(language::string(Label::EmuCardUnsupportedOld)),
            Old3dsTier::Good => {}
        }
    }
    parts.push(language::string(primary));
    if let InstallMode::Standalone(emu) = plan.mode {
        let name = standalone_name(emu);
        let status = match detected.status(emu) {
            Some(true) => language::fill(Label::EmuNoteInstalled, &[name]),
            Some(false) => language::fill(Label::EmuNoteNotInstalled, &[name]),
            None => language::string(Label::SettingGamesUnreadNote),
        };
        parts.push(status);
    }
    parts.join(" ")
}
