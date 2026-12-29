//! Pure destination and HOME Menu icon planner for retro ROMs.

use super::limits::{self, Incoming};
use super::prefs::Prefs;
use super::{
    ConsoleModel, GlobalDefault, InstallMode, Plan, Support, canonical_system_key, default_plan, is_core_allowed,
    standalones_for,
};
use crate::paths;
use crate::platform::{Media, Title};
use crate::retroarch::system::System;
use crate::storage::Storage;
use crate::wrap;

/// Planned SD destination and HOME Menu actions for one ROM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetroInstallPlan {
    /// Canonical emulator policy key for this ROM.
    pub emu_key: &'static str,
    /// Effective launch plan resolved from preferences and hardware model.
    pub plan: Plan,
    /// Canonical destination folder on the SD card.
    pub dest_dir: String,
    /// Final SD path where the ROM will live.
    pub dest_path: String,
    /// Whether the ROM must be copied into `dest_dir`.
    pub needs_copy: bool,
    /// Existing SD wrapper title ID pointing to `dest_path`.
    pub existing_wrapper: Option<u64>,
    /// Core key for building a HOME Menu wrapper, when enabled.
    pub install_home_icon: Option<String>,
    /// Whether installing the HOME Menu icon exceeds 300 titles.
    pub home_limit_exceeded: bool,
}

impl RetroInstallPlan {
    /// Whether installing performs a copy or builds an icon.
    pub fn is_actionable(&self) -> bool {
        self.needs_copy || self.install_home_icon.is_some()
    }
}

/// Canonical emulator policy key for `system` and `rom_path`.
#[optimize(size)]
pub fn emu_system_key(system: System, rom_path: &str) -> &'static str {
    if system == System::Nes && paths::has_extension(paths::name(rom_path), &["fds"]) { "fds" } else { system.key() }
}

/// Default SD ROM folder for a known emulator system key.
#[optimize(size)]
pub fn default_rom_folder(system_key: &str) -> Option<&'static str> {
    let canonical = canonical_system_key(system_key)?;
    if canonical == "fds" {
        return Some(System::Nes.folder());
    }
    if let Some(system) = System::ALL.into_iter().find(|sys| canonical_system_key(sys.key()) == Some(canonical)) {
        return Some(system.folder());
    }
    match canonical {
        "psx" => Some("/roms/psx"),
        "n64" => Some("/roms/n64"),
        "lynx" => Some("/roms/lynx"),
        "ngpc" => Some(System::Ngp.folder()),
        "wsc" => Some(System::Ws.folder()),
        "megacd" => Some("/roms/megacd"),
        "32x" => Some("/roms/32x"),
        "pico" => Some("/roms/pico"),
        "arcade" => Some("/roms/arcade"),
        _ => None,
    }
}

/// Finds an installed SD wrapper title pointing to `dest_path`.
#[optimize(size)]
pub fn existing_wrapper_for(titles: &[Title], dest_path: &str) -> Option<u64> {
    titles.iter().find_map(|title| {
        if title.media != Some(Media::Sd) {
            return None;
        }
        let starts = title.starts.as_deref()?;
        let path = starts.card_path()?;
        paths::is_same(path, dest_path).then_some(title.id)
    })
}

/// Rejects standalone overrides incompatible with `canonical`.
#[optimize(size)]
fn sanitize_plan(canonical: &str, model: ConsoleModel, global: GlobalDefault, plan: Plan) -> Option<Plan> {
    match plan.mode {
        InstallMode::Standalone(emu) if !standalones_for(canonical).contains(&emu) => {
            default_plan(canonical, model, global)
        }
        _ => Some(plan),
    }
}

/// Normalized SD destination folder for `plan`.
#[optimize(size)]
fn dest_dir_for(plan: &Plan, default_dir: &str) -> Option<String> {
    let chosen_dir = match plan.mode {
        InstallMode::Standalone(emu) => emu.rom_folder().unwrap_or(default_dir),
        _ => default_dir,
    };
    let dest_dir = paths::normalize(chosen_dir)?;
    (dest_dir != "/" && Storage::of(&dest_dir) == Some(Storage::Sd)).then_some(dest_dir)
}

/// Whether `core_key` is valid for `canonical`, `dest_path`, and `model`.
#[optimize(size)]
fn is_core_allowed_for(canonical: &str, core_key: &str, dest_path: &str, model: ConsoleModel) -> bool {
    if !is_core_allowed(core_key, model) {
        return false;
    }
    if let Some(system) = System::ALL.into_iter().find(|sys| canonical_system_key(sys.key()) == Some(canonical)) {
        return system.cores().iter().any(|core| core.key == core_key && core.takes(dest_path));
    }
    match canonical {
        "fds" => System::Nes.cores().iter().any(|core| core.key == core_key && core.takes(dest_path)),
        "ngpc" => System::Ngp.cores().iter().any(|core| core.key == core_key && core.takes(dest_path)),
        "wsc" => System::Ws.cores().iter().any(|core| core.key == core_key && core.takes(dest_path)),
        "megacd" => matches!(core_key, "genesis_plus_gx" | "picodrive"),
        "32x" | "pico" => core_key == "picodrive",
        "psx" => core_key == "pcsx_rearmed",
        "lynx" => core_key == "handy",
        "arcade" => core_key == "fbneo",
        _ => false,
    }
}

/// Whether building a wrapper for `dest_path` exceeds 300 SD titles.
#[optimize(size)]
pub fn exceeds_home_limit(titles: &[Title], core_key: &str, dest_path: &str) -> bool {
    let candidate = wrap::allocate_title_id_with(core_key, dest_path, |id| titles.iter().any(|title| title.id == id));
    match candidate {
        Some(id) => {
            let budget = limits::budget(titles, &[Incoming::Title(id)]);
            budget.home.after > budget.home.now && budget.home.exceeds()
        }
        None => true,
    }
}

/// Plans SD placement and HOME Menu wrapper creation for `rom_path`.
#[optimize(size)]
pub fn plan_retro_install(
    rom_path: &str,
    system: System,
    prefs: &Prefs,
    model: ConsoleModel,
    titles: &[Title],
) -> Option<RetroInstallPlan> {
    let emu_key = emu_system_key(system, rom_path);
    plan_for_key(rom_path, emu_key, system.folder(), prefs, model, titles)
}

/// Plans placement and icon creation for an explicit emulator key.
#[optimize(size)]
pub fn plan_for_key(
    rom_path: &str,
    emu_key: &str,
    default_dir: &str,
    prefs: &Prefs,
    model: ConsoleModel,
    titles: &[Title],
) -> Option<RetroInstallPlan> {
    let canonical = canonical_system_key(emu_key)?;
    if !rom_path.starts_with('/') || rom_path.ends_with('/') || Storage::of(rom_path) != Some(Storage::Sd) {
        return None;
    }
    let normalized = paths::normalize(rom_path)?;
    if normalized == "/" {
        return None;
    }
    let file_name = paths::name(&normalized);
    if !paths::is_valid_name(file_name) {
        return None;
    }

    let mut plan = sanitize_plan(canonical, model, prefs.global, prefs.resolve(canonical, Some(&normalized), model)?)?;
    let mut dest_dir = dest_dir_for(&plan, default_dir)?;

    let parent = paths::parent(&normalized);
    let mut in_folder = paths::is_same(parent, &dest_dir) || paths::is_inside(&dest_dir, parent);
    if !in_folder {
        let joined = paths::join(&dest_dir, file_name);
        if paths::normalize(&joined).is_some()
            && Storage::of(&joined) == Some(Storage::Sd)
            && prefs.game(&joined).is_some()
        {
            plan = sanitize_plan(canonical, model, prefs.global, prefs.resolve(canonical, Some(&joined), model)?)?;
            dest_dir = dest_dir_for(&plan, default_dir)?;
            in_folder = paths::is_same(parent, &dest_dir) || paths::is_inside(&dest_dir, parent);
        }
    }

    let is_enabled = plan.mode != InstallMode::Off && plan.support != Support::UnsupportedOnOld3ds;
    let needs_copy = is_enabled && !in_folder;
    let dest_path = if needs_copy {
        let joined = paths::join(&dest_dir, file_name);
        if paths::normalize(&joined).is_none() || Storage::of(&joined) != Some(Storage::Sd) {
            return None;
        }
        joined
    } else {
        normalized
    };

    let existing_wrapper = existing_wrapper_for(titles, &dest_path);
    let wants_icon = matches!(plan.mode, InstallMode::HomeIcon | InstallMode::SharedCoreIcon)
        && plan.support != Support::UnsupportedOnOld3ds
        && existing_wrapper.is_none();
    let install_home_icon = wants_icon
        .then(|| plan.core_key())
        .flatten()
        .filter(|key| is_core_allowed_for(canonical, key, &dest_path, model))
        .map(str::to_string);
    let home_limit_exceeded =
        install_home_icon.as_deref().is_some_and(|core_key| exceeds_home_limit(titles, core_key, &dest_path));

    Some(RetroInstallPlan {
        emu_key: canonical,
        plan,
        dest_dir,
        dest_path,
        needs_copy,
        existing_wrapper,
        install_home_icon,
        home_limit_exceeded,
    })
}

#[cfg(test)]
mod tests;
