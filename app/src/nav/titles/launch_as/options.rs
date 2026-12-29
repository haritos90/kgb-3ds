//! Hardware-valid Launch as options, mode labels, and save notes.

use server::emu::detect::{self, SaveTarget};
use server::emu::prefs::{LaunchTarget, Prefs};
use server::emu::{self, ConsoleModel, InstallMode, LaunchCapability, StandaloneEmu, Support};
use server::paths;
use server::platform::{Media, Runner, Title};
use server::retroarch::{Core, System};
use server::roms::RomKind;
use server::titles::forwarder::{self, Target};
use server::titles::rows::Row;
use server::wrap::sync::jobs::is_protected_title;
use ui::Label;

use crate::language;

/// Installed ROM-outside wrapper title backing an emulated game row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledIcon {
    pub title_id: u64,
    pub media: Media,
    pub size: u64,
    pub core: Option<String>,
}

/// Emulated game row eligible for per-game Launch as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmulatedRow {
    pub rom_path: String,
    pub name: String,
    pub system: System,
    pub wrapper: Option<InstalledIcon>,
}

/// Concrete Launch as options, active target, current match, and default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub targets: Vec<LaunchTarget>,
    pub active: LaunchTarget,
    pub current: Option<usize>,
    pub default: Option<usize>,
}

/// Canonical emulator policy key for `system` and `rom_path`.
#[optimize(size)]
pub fn emu_system_key(system: System, rom_path: &str) -> &'static str {
    if system == System::Nes && paths::has_extension(paths::name(rom_path), &["fds"]) { "fds" } else { system.key() }
}

/// Whether RetroArch `core_key` is usable on `model`.
#[optimize(size)]
fn is_core_allowed(core_key: &str, model: ConsoleModel) -> bool {
    match model {
        ConsoleModel::New3ds => true,
        ConsoleModel::Old3ds => !matches!(core_key, "snes9x2010" | "snes9x" | "pcsx_rearmed" | "fbneo"),
    }
}

/// Standalone emulators supporting `system` and `rom_path`.
#[optimize(size)]
fn standalones_for(system: System, rom_path: &str) -> &'static [StandaloneEmu] {
    match system {
        System::Vb => &[StandaloneEmu::RedViper],
        System::Snes => &[StandaloneEmu::Snes9x3ds],
        System::Pce => &[StandaloneEmu::TemperPce],
        System::Nes if !paths::has_extension(paths::name(rom_path), &["fds"]) => &[StandaloneEmu::VirtuaNes],
        System::Md | System::Sms | System::Gg => &[StandaloneEmu::PicoDrive3ds],
        System::Gb | System::Gbc => &[StandaloneEmu::GameYob, StandaloneEmu::Mgba],
        _ => &[],
    }
}

/// Translation label naming standalone emulator `emu`.
#[optimize(size)]
pub fn standalone_label(emu: StandaloneEmu) -> Label {
    match emu {
        StandaloneEmu::RedViper => Label::ViaRedViper,
        StandaloneEmu::Snes9x3ds => Label::ViaSnes9x3ds,
        StandaloneEmu::TemperPce => Label::ViaTemperPce,
        StandaloneEmu::VirtuaNes => Label::ViaVirtuaNes,
        StandaloneEmu::PicoDrive3ds => Label::ViaPicodrive3ds,
        StandaloneEmu::GameYob => Label::ViaGameyob,
        StandaloneEmu::Mgba => Label::ViaMgba,
        StandaloneEmu::DaedalusX64 => Label::ViaDaedalusx64,
    }
}

#[optimize(size)]
fn core_display(core_key: Option<&str>, system: System) -> &str {
    match core_key {
        Some(key) => match Core::by_key(key) {
            Some(core) => core.short_name(),
            None => key,
        },
        None => system.cores().first().map_or("", |core| core.short_name()),
    }
}

/// Concrete human-readable label for `target` on `system`.
#[optimize(size)]
pub fn mode_label(target: &LaunchTarget, system: System) -> String {
    match target {
        LaunchTarget::HomeIcon { core: None } => language::string(Label::FlagHomeMenu),
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } => {
            language::fill(Label::LaunchAsHomeIcon, &[core_display(core.as_deref(), system)])
        }
        LaunchTarget::RomFolder { core } => {
            language::fill(Label::LaunchAsRomFolder, &[core_display(core.as_deref(), system)])
        }
        LaunchTarget::Standalone(emu) => language::string(standalone_label(*emu)),
    }
}

#[optimize(size)]
fn wrapper_from_title(title: &Title) -> Option<InstalledIcon> {
    if title.media != Some(Media::Sd) || is_protected_title(title.id) {
        return None;
    }
    let starts = title.starts.as_deref()?;
    starts.card_path()?;
    if starts.is_there != Some(true) {
        return None;
    }
    let core = match &starts.runner {
        Runner::Core(info) => Some(info.key.clone()),
        _ => None,
    };
    Some(InstalledIcon { title_id: title.id, media: Media::Sd, size: title.size, core })
}

#[optimize(size)]
pub(in super::super) fn matching_wrapper(titles: &[Title], rom_path: &str) -> Option<InstalledIcon> {
    if rom_path.is_empty() {
        return None;
    }
    titles
        .iter()
        .filter(|title| {
            title
                .starts
                .as_deref()
                .and_then(|starts| starts.card_path())
                .is_some_and(|path| paths::is_same(path, rom_path))
        })
        .find_map(wrapper_from_title)
}

/// Identifies an emulated game row eligible for Launch as.
#[optimize(size)]
pub fn emulated_row(row: &Row, titles: &[Title]) -> Option<EmulatedRow> {
    match row {
        Row::Rom { rom } => {
            let RomKind::Retro(system) = rom.kind else { return None };
            let wrapper = matching_wrapper(titles, &rom.path);
            Some(EmulatedRow { rom_path: rom.path.clone(), name: rom.name().to_string(), system, wrapper })
        }
        Row::Title { family, .. } => {
            let base = family.base.as_ref()?;
            let starts = family.starts()?;
            let rom_path = starts.card_path()?.to_string();
            let Target::Retro(system) = forwarder::target(starts) else { return None };
            let wrapper = wrapper_from_title(base)?;
            Some(EmulatedRow { rom_path, name: family.name.clone(), system, wrapper: Some(wrapper) })
        }
        Row::Section { .. } | Row::File { .. } | Row::Firm { .. } => None,
    }
}

#[inline(never)]
#[optimize(size)]
fn allowed_cores(system: System, rom_path: &str, model: ConsoleModel) -> Vec<Core> {
    let emu_key = emu_system_key(system, rom_path);
    let mut cores = Vec::new();
    for &core in system.cores() {
        if (rom_path.is_empty() || core.takes(rom_path)) && is_core_allowed(core.key, model) {
            cores.push(core);
        }
    }
    if let Some(preferred) = emu::fallback_retroarch_core(emu_key, model)
        && let Some(pos) = cores.iter().position(|core| core.key == preferred)
    {
        let first = cores.remove(pos);
        cores.insert(0, first);
    }
    cores
}

#[inline(never)]
#[optimize(size)]
fn effective_target(
    emulated: &EmulatedRow,
    targets: &[LaunchTarget],
    prefs: &Prefs,
    model: ConsoleModel,
) -> LaunchTarget {
    let emu_key = emu_system_key(emulated.system, &emulated.rom_path);
    let fallback_core = emu::fallback_retroarch_core(emu_key, model)
        .or_else(|| emulated.system.cores().first().map(|core| core.key))
        .map(str::to_string);
    if let Some(wrapper) = &emulated.wrapper {
        return LaunchTarget::HomeIcon { core: wrapper.core.clone() };
    }
    if let Some(saved) = prefs.game(&emulated.rom_path) {
        match saved {
            LaunchTarget::Standalone(emu) if targets.contains(&LaunchTarget::Standalone(*emu)) => {
                return LaunchTarget::Standalone(*emu);
            }
            LaunchTarget::RomFolder { core }
            | LaunchTarget::HomeIcon { core }
            | LaunchTarget::SharedCoreIcon { core } => {
                let resolved = LaunchTarget::RomFolder { core: core.clone().or_else(|| fallback_core.clone()) };
                if targets.contains(&resolved) {
                    return resolved;
                }
            }
            LaunchTarget::Standalone(_) => {}
        }
    }
    if let Some(plan) = prefs.resolve(emu_key, None, model) {
        match plan.mode {
            InstallMode::Standalone(emu) if targets.contains(&LaunchTarget::Standalone(emu)) => {
                return LaunchTarget::Standalone(emu);
            }
            InstallMode::RomFolder | InstallMode::HomeIcon | InstallMode::SharedCoreIcon => {
                if let Some(core) = plan.core_key() {
                    let resolved = LaunchTarget::RomFolder { core: Some(core.into()) };
                    if targets.contains(&resolved) {
                        return resolved;
                    }
                }
            }
            InstallMode::Standalone(_) | InstallMode::Off => {}
        }
    }
    LaunchTarget::RomFolder { core: fallback_core }
}

#[inline(never)]
#[optimize(size)]
fn push_core_pair(targets: &mut Vec<LaunchTarget>, key: &str) {
    targets.push(LaunchTarget::HomeIcon { core: Some(key.into()) });
    targets.push(LaunchTarget::RomFolder { core: Some(key.into()) });
}

/// Builds concrete valid Launch as options for `emulated`.
#[inline(never)]
#[optimize(size)]
pub fn options_for(emulated: &EmulatedRow, titles: &[Title], prefs: &Prefs, model: ConsoleModel) -> Option<Offer> {
    let emu_key = emu_system_key(emulated.system, &emulated.rom_path);
    let plan = prefs.resolve(emu_key, None, model);
    let cores = if plan.as_ref().is_some_and(|item| item.support == Support::UnsupportedOnOld3ds) {
        Vec::new()
    } else {
        allowed_cores(emulated.system, &emulated.rom_path, model)
    };
    let mut targets = Vec::new();
    if let Some(primary) = cores.first() {
        push_core_pair(&mut targets, primary.key);
    }
    for &emu in standalones_for(emulated.system, &emulated.rom_path) {
        if detect::installed(titles, emu).is_some() {
            targets.push(LaunchTarget::Standalone(emu));
        }
    }
    for core in cores.iter().skip(1) {
        push_core_pair(&mut targets, core.key);
    }
    if targets.is_empty() {
        return None;
    }

    let active = effective_target(emulated, &targets, prefs, model);
    let current = targets.iter().position(|target| target == &active);
    let default = plan.and_then(|plan| {
        let wanted = match plan.mode {
            InstallMode::Standalone(emu) => LaunchTarget::Standalone(emu),
            InstallMode::HomeIcon | InstallMode::SharedCoreIcon => {
                LaunchTarget::HomeIcon { core: Some(plan.core_key()?.into()) }
            }
            InstallMode::RomFolder => LaunchTarget::RomFolder { core: Some(plan.core_key()?.into()) },
            InstallMode::Off => return None,
        };
        targets.iter().position(|target| *target == wanted)
    });
    Some(Offer { targets, active, current, default })
}

#[optimize(size)]
fn save_target_of(target: &LaunchTarget) -> SaveTarget<'_> {
    match target {
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } | LaunchTarget::RomFolder { core } => {
            core.as_deref().map_or(SaveTarget::Unknown, SaveTarget::RetroArch)
        }
        LaunchTarget::Standalone(emu) => SaveTarget::Standalone(*emu),
    }
}

#[optimize(size)]
fn retroarch_core_of(target: &LaunchTarget) -> Option<&str> {
    match target {
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } | LaunchTarget::RomFolder { core } => {
            core.as_deref()
        }
        LaunchTarget::Standalone(_) => None,
    }
}

/// Explains ROM and save behavior for choosing `option` from `current`.
#[optimize(size)]
pub fn save_note(emulated: &EmulatedRow, current: &LaunchTarget, option: &LaunchTarget, model: ConsoleModel) -> String {
    let from = save_target_of(current);
    let to = save_target_of(option);
    let same_core = retroarch_core_of(current).is_some() && retroarch_core_of(current) == retroarch_core_of(option);
    let compat = detect::can_migrate_save_for(&emulated.rom_path, &from, &to);

    let main = match option {
        LaunchTarget::HomeIcon { .. } | LaunchTarget::SharedCoreIcon { .. } if same_core => Label::LaunchAsNoteHomeSame,
        LaunchTarget::RomFolder { .. } if same_core => Label::LaunchAsNoteFolderSame,
        LaunchTarget::HomeIcon { .. } | LaunchTarget::SharedCoreIcon { .. } | LaunchTarget::RomFolder { .. } => {
            if compat {
                Label::LaunchAsNoteCoreCompat
            } else {
                Label::LaunchAsNoteCoreSeparate
            }
        }
        LaunchTarget::Standalone(_) => {
            if compat {
                Label::LaunchAsNoteStandaloneCompat
            } else {
                Label::LaunchAsNoteStandaloneSeparate
            }
        }
    };

    let mut text = language::string(main);
    if let LaunchTarget::Standalone(emu) = option
        && emu.launch_capability() == LaunchCapability::MenuOnly
    {
        text.push(' ');
        text.push_str(language::text(Label::LaunchAsNoteMenuOnly));
    }
    let emu_key = emu_system_key(emulated.system, &emulated.rom_path);
    if emu::default_plan(emu_key, model, emu::GlobalDefault::HomeIcon)
        .is_some_and(|plan| plan.support == Support::OptInSlowOnOld3ds)
    {
        text.push(' ');
        text.push_str(language::text(Label::LaunchAsNoteSlowOld));
    }
    text
}
