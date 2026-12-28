//! Hardware-valid Launch as options, mode labels, and save notes.

use server::emu::detect::{self, SaveTarget};
use server::emu::prefs::{LaunchTarget, Prefs};
use server::emu::{self, ConsoleModel, InstallMode, LaunchCapability, StandaloneEmu, Support};
use server::paths;
use server::platform::{Media, Runner, Title};
use server::retroarch::{Core, System};
use server::roms::RomKind;
use server::title_id;
use server::titles::forwarder::{self, Target};
use server::titles::rows::Row;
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

/// Concrete Launch as options, current selection, and default index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub targets: Vec<LaunchTarget>,
    pub current: usize,
    pub default: Option<usize>,
}

/// Canonical emulator policy key for `system` and `rom_path`.
pub fn emu_system_key(system: System, rom_path: &str) -> &'static str {
    if system == System::Nes && paths::has_extension(paths::name(rom_path), &["fds"]) { "fds" } else { system.key() }
}

/// Whether RetroArch `core_key` is usable on `model`.
fn is_core_allowed(core_key: &str, model: ConsoleModel) -> bool {
    match model {
        ConsoleModel::New3ds => true,
        ConsoleModel::Old3ds => !matches!(core_key, "snes9x2010" | "snes9x" | "pcsx_rearmed" | "fbneo"),
    }
}

/// Standalone emulators supporting `system` and `rom_path`.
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

fn core_display(core_key: Option<&str>, system: System) -> &str {
    match core_key.and_then(Core::by_key).or_else(|| system.cores().first().copied()) {
        Some(core) => core.short_name(),
        None => core_key.unwrap_or_default(),
    }
}

/// Concrete human-readable label for `target` on `system`.
#[optimize(size)]
pub fn mode_label(target: &LaunchTarget, system: System) -> String {
    match target {
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } => {
            language::fill(Label::LaunchAsHomeIcon, &[core_display(core.as_deref(), system)])
        }
        LaunchTarget::RomFolder { core } => {
            language::fill(Label::LaunchAsRomFolder, &[core_display(core.as_deref(), system)])
        }
        LaunchTarget::Standalone(emu) => language::string(standalone_label(*emu)),
    }
}

fn is_protected_title(id: u64) -> bool {
    id == title_id::OWN
        || title_id::is_system(id)
        || StandaloneEmu::ALL.iter().any(|emu| emu.matches_id(id))
        || System::ALL.into_iter().flat_map(System::cores).any(|core| core.title_id() == id)
}

fn wrapper_from_title(title: &Title) -> Option<InstalledIcon> {
    if title.media != Some(Media::Sd) || is_protected_title(title.id) {
        return None;
    }
    let starts = title.starts.as_deref()?;
    starts.card_path()?;
    if starts.is_there == Some(false) {
        return None;
    }
    let core = match &starts.runner {
        Runner::Core(info) => Some(info.key.clone()),
        _ => None,
    };
    Some(InstalledIcon { title_id: title.id, media: Media::Sd, size: title.size, core })
}

fn matching_wrapper(titles: &[Title], rom_path: &str) -> Option<InstalledIcon> {
    if rom_path.is_empty() {
        return None;
    }
    titles
        .iter()
        .find(|title| {
            title
                .starts
                .as_deref()
                .and_then(|starts| starts.card_path())
                .is_some_and(|path| paths::is_same(path, rom_path))
        })
        .and_then(wrapper_from_title)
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

fn allowed_cores(system: System, rom_path: &str, model: ConsoleModel) -> Vec<Core> {
    let emu_key = emu_system_key(system, rom_path);
    let takes = |core: &Core| rom_path.is_empty() || core.takes(rom_path);
    let mut cores: Vec<Core> =
        system.cores().iter().copied().filter(|core| takes(core) && is_core_allowed(core.key, model)).collect();
    if let Some(preferred) = emu::fallback_retroarch_core(emu_key, model)
        && let Some(pos) = cores.iter().position(|core| core.key == preferred)
    {
        let first = cores.remove(pos);
        cores.insert(0, first);
    }
    cores
}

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
        let core = wrapper.core.clone().or(fallback_core);
        return LaunchTarget::HomeIcon { core };
    }
    if let Some(saved) = prefs.game(&emulated.rom_path) {
        match saved {
            LaunchTarget::Standalone(emu) if targets.contains(&LaunchTarget::Standalone(*emu)) => {
                return LaunchTarget::Standalone(*emu);
            }
            LaunchTarget::RomFolder { core } => {
                let resolved = LaunchTarget::RomFolder { core: core.clone().or_else(|| fallback_core.clone()) };
                if targets.contains(&resolved) {
                    return resolved;
                }
            }
            LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } => {
                let resolved = LaunchTarget::RomFolder { core: core.clone().or_else(|| fallback_core.clone()) };
                if targets.contains(&resolved) {
                    return resolved;
                }
            }
            LaunchTarget::Standalone(_) => {}
        }
    }
    if let Some(plan) = emu::default_plan(emu_key, model, prefs.global)
        && let InstallMode::Standalone(emu) = plan.mode
        && targets.contains(&LaunchTarget::Standalone(emu))
    {
        return LaunchTarget::Standalone(emu);
    }
    LaunchTarget::RomFolder { core: fallback_core }
}

/// Builds concrete valid Launch as options for `emulated`.
#[optimize(size)]
pub fn options_for(emulated: &EmulatedRow, titles: &[Title], prefs: &Prefs, model: ConsoleModel) -> Option<Offer> {
    let emu_key = emu_system_key(emulated.system, &emulated.rom_path);
    let plan = emu::default_plan(emu_key, model, prefs.global);
    let cores = if plan.as_ref().is_some_and(|item| item.support == Support::UnsupportedOnOld3ds) {
        Vec::new()
    } else {
        allowed_cores(emulated.system, &emulated.rom_path, model)
    };
    let detected: Vec<StandaloneEmu> = standalones_for(emulated.system, &emulated.rom_path)
        .iter()
        .copied()
        .filter(|emu| detect::installed(titles, *emu).is_some())
        .collect();

    let mut targets = Vec::new();
    if let Some(primary) = cores.first() {
        targets.push(LaunchTarget::HomeIcon { core: Some(primary.key.into()) });
        targets.push(LaunchTarget::RomFolder { core: Some(primary.key.into()) });
    }
    for emu in &detected {
        targets.push(LaunchTarget::Standalone(*emu));
    }
    for core in cores.iter().skip(1) {
        targets.push(LaunchTarget::HomeIcon { core: Some(core.key.into()) });
        targets.push(LaunchTarget::RomFolder { core: Some(core.key.into()) });
    }
    if targets.is_empty() {
        return None;
    }

    let active = effective_target(emulated, &targets, prefs, model);
    let current = targets.iter().position(|target| target == &active).unwrap_or(0);
    let default = plan.and_then(|plan| match plan.mode {
        InstallMode::Standalone(emu) => targets.iter().position(|target| *target == LaunchTarget::Standalone(emu)),
        InstallMode::HomeIcon | InstallMode::SharedCoreIcon => {
            let key = plan.core_key()?;
            targets
                .iter()
                .position(|target| matches!(target, LaunchTarget::HomeIcon { core } if core.as_deref() == Some(key)))
        }
        InstallMode::RomFolder => {
            let key = plan.core_key()?;
            targets
                .iter()
                .position(|target| matches!(target, LaunchTarget::RomFolder { core } if core.as_deref() == Some(key)))
        }
        InstallMode::Off => None,
    });
    Some(Offer { targets, current, default })
}

fn save_target_of(target: &LaunchTarget) -> SaveTarget<'_> {
    match target {
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } | LaunchTarget::RomFolder { core } => {
            core.as_deref().map_or(SaveTarget::Unknown, SaveTarget::RetroArch)
        }
        LaunchTarget::Standalone(emu) => SaveTarget::Standalone(*emu),
    }
}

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
