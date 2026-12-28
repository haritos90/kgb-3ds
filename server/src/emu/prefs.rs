//! Forward-compatible INI preferences for emulator launch overrides.

use std::borrow::Cow;

use super::{
    Achievements, ConsoleModel, GlobalDefault, InstallMode, Plan, StandaloneEmu, canonical_system_key, default_plan,
    fallback_retroarch_core,
};
use crate::paths;

pub const MAX_SYSTEM_OVERRIDES: usize = 64;
pub const MAX_GAME_OVERRIDES: usize = 512;

const MAX_SYSTEM_KEY_BYTES: usize = 32;
const MAX_CORE_KEY_BYTES: usize = 48;
const MAX_ROM_KEY_BYTES: usize = 512;
const MAX_PARSE_LINES: usize = 4096;
const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// Concrete launch mode and optional RetroArch core override.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    HomeIcon { core: Option<String> },
    SharedCoreIcon { core: Option<String> },
    RomFolder { core: Option<String> },
    Standalone(StandaloneEmu),
}

impl LaunchTarget {
    pub fn install_mode(&self) -> InstallMode {
        match self {
            LaunchTarget::HomeIcon { .. } => InstallMode::HomeIcon,
            LaunchTarget::SharedCoreIcon { .. } => InstallMode::SharedCoreIcon,
            LaunchTarget::RomFolder { .. } => InstallMode::RomFolder,
            LaunchTarget::Standalone(emu) => InstallMode::Standalone(*emu),
        }
    }

    /// Parses one INI target value, rejecting invalid core keys.
    pub fn parse(value: &str) -> Option<LaunchTarget> {
        let (head, rest) = value.split_once(':').map_or((value, None), |(head, tail)| (head, Some(tail)));
        match (head, rest) {
            ("home_icon", None) => Some(LaunchTarget::HomeIcon { core: None }),
            ("home_icon", Some(core)) if is_valid_core_key(core) => {
                Some(LaunchTarget::HomeIcon { core: Some(core.into()) })
            }
            ("shared_core", None) => Some(LaunchTarget::SharedCoreIcon { core: None }),
            ("shared_core", Some(core)) if is_valid_core_key(core) => {
                Some(LaunchTarget::SharedCoreIcon { core: Some(core.into()) })
            }
            ("rom_folder", None) => Some(LaunchTarget::RomFolder { core: None }),
            ("rom_folder", Some(core)) if is_valid_core_key(core) => {
                Some(LaunchTarget::RomFolder { core: Some(core.into()) })
            }
            ("standalone", Some(name)) => StandaloneEmu::parse(name).map(LaunchTarget::Standalone),
            _ => None,
        }
    }

    fn is_valid(&self) -> bool {
        match self {
            LaunchTarget::HomeIcon { core }
            | LaunchTarget::SharedCoreIcon { core }
            | LaunchTarget::RomFolder { core } => core.as_deref().is_none_or(is_valid_core_key),
            LaunchTarget::Standalone(_) => true,
        }
    }

    fn write_to(&self, out: &mut String) {
        let write_core = |out: &mut String, tag: &str, core: Option<&str>| {
            out.push_str(tag);
            if let Some(name) = core {
                out.push(':');
                out.push_str(name);
            }
        };
        match self {
            LaunchTarget::HomeIcon { core } => write_core(out, "home_icon", core.as_deref()),
            LaunchTarget::SharedCoreIcon { core } => write_core(out, "shared_core", core.as_deref()),
            LaunchTarget::RomFolder { core } => write_core(out, "rom_folder", core.as_deref()),
            LaunchTarget::Standalone(emu) => {
                out.push_str("standalone:");
                out.push_str(emu.key());
            }
        }
    }
}

/// Per-system override state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SystemOverride {
    #[default]
    Auto,
    Off,
    Concrete(LaunchTarget),
}

impl SystemOverride {
    /// Parses `auto`, `off`, or a concrete launch target.
    pub fn parse(value: &str) -> Option<SystemOverride> {
        match value {
            "auto" => Some(SystemOverride::Auto),
            "off" => Some(SystemOverride::Off),
            other => LaunchTarget::parse(other).map(SystemOverride::Concrete),
        }
    }

    fn is_valid(&self) -> bool {
        match self {
            SystemOverride::Auto | SystemOverride::Off => true,
            SystemOverride::Concrete(target) => target.is_valid(),
        }
    }

    fn write_to(&self, out: &mut String) {
        match self {
            SystemOverride::Auto => out.push_str("auto"),
            SystemOverride::Off => out.push_str("off"),
            SystemOverride::Concrete(target) => target.write_to(out),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    General,
    Systems,
    Games,
    Unknown,
}

/// Stored global, per-system, and per-game launch preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    pub global: GlobalDefault,
    systems: Vec<(String, SystemOverride)>,
    games: Vec<(String, LaunchTarget)>,
}

impl Prefs {
    /// Parses INI text, ignoring unknown sections, keys, and values.
    pub fn parse(text: &str) -> Prefs {
        let mut prefs = Prefs::default();
        let mut section = Section::None;
        let body = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
        for line in body.lines().take(MAX_PARSE_LINES) {
            if line.chars().any(char::is_control) {
                continue;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(['#', ';']) {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                section = parse_section(trimmed);
                continue;
            }
            prefs.apply_line(section, trimmed);
        }
        prefs
    }

    fn apply_line(&mut self, section: Section, line: &str) {
        match section {
            Section::General => {
                let Some((key, value)) = line.split_once('=') else { return };
                if key.trim() == "global"
                    && let Some(mode) = GlobalDefault::parse(value.trim())
                {
                    self.global = mode;
                }
            }
            Section::Systems => {
                let Some((key, value)) = line.split_once('=') else { return };
                if let Some(setting) = SystemOverride::parse(value.trim()) {
                    self.set_system(key.trim(), setting);
                }
            }
            Section::Games => {
                // Split on last `=` so ROM names may contain `=`.
                let Some((key, value)) = line.rsplit_once('=') else { return };
                if let Some(target) = LaunchTarget::parse(value.trim()) {
                    self.set_game(key.trim(), target);
                }
            }
            Section::None | Section::Unknown => {}
        }
    }

    /// Formats deterministic LF-terminated INI with sorted keys.
    pub fn format(&self) -> String {
        let mut out = String::new();
        out.push_str("[general]\nglobal = ");
        out.push_str(self.global.as_str());
        out.push('\n');
        if !self.systems.is_empty() {
            out.push_str("\n[systems]\n");
            let mut entries: Vec<(&str, &SystemOverride)> =
                self.systems.iter().map(|(key, val)| (key.as_str(), val)).collect();
            entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
            for (key, setting) in entries {
                out.push_str(key);
                out.push_str(" = ");
                setting.write_to(&mut out);
                out.push('\n');
            }
        }
        if !self.games.is_empty() {
            out.push_str("\n[games]\n");
            let mut entries: Vec<(&str, &LaunchTarget)> =
                self.games.iter().map(|(key, val)| (key.as_str(), val)).collect();
            entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
            for (key, target) in entries {
                out.push_str(key);
                out.push_str(" = ");
                target.write_to(&mut out);
                out.push('\n');
            }
        }
        out
    }

    pub fn system(&self, system_key: &str) -> SystemOverride {
        self.find_system(system_key).cloned().unwrap_or(SystemOverride::Auto)
    }

    fn find_system(&self, system_key: &str) -> Option<&SystemOverride> {
        let at = self.systems.binary_search_by(|(key, _)| key.as_str().cmp(system_key)).ok()?;
        Some(&self.systems[at].1)
    }

    pub fn set_system(&mut self, system_key: &str, setting: SystemOverride) -> bool {
        if !is_valid_system_key(system_key) || !setting.is_valid() {
            return false;
        }
        insert_capped(&mut self.systems, system_key.to_string(), setting, MAX_SYSTEM_OVERRIDES)
    }

    pub fn clear_system(&mut self, system_key: &str) -> bool {
        match self.systems.binary_search_by(|(key, _)| key.as_str().cmp(system_key)) {
            Ok(at) => {
                self.systems.remove(at);
                true
            }
            Err(_) => false,
        }
    }

    pub fn system_count(&self) -> usize {
        self.systems.len()
    }

    pub fn game(&self, rom_path: &str) -> Option<&LaunchTarget> {
        let folded = fold_rom_key(rom_path)?;
        let at = self.games.binary_search_by(|(key, _)| key.as_str().cmp(folded.as_str())).ok()?;
        Some(&self.games[at].1)
    }

    pub fn set_game(&mut self, rom_path: &str, target: LaunchTarget) -> bool {
        if !target.is_valid() {
            return false;
        }
        let Some(folded) = fold_rom_key(rom_path) else { return false };
        insert_capped(&mut self.games, folded, target, MAX_GAME_OVERRIDES)
    }

    pub fn remove_game(&mut self, rom_path: &str) -> bool {
        let Some(folded) = fold_rom_key(rom_path) else { return false };
        match self.games.binary_search_by(|(key, _)| key.as_str().cmp(folded.as_str())) {
            Ok(at) => {
                self.games.remove(at);
                true
            }
            Err(_) => false,
        }
    }

    pub fn game_count(&self) -> usize {
        self.games.len()
    }

    /// Resolves effective plan with per-game, per-system, then global defaults.
    pub fn resolve(&self, system_key: &str, rom_path: Option<&str>, model: ConsoleModel) -> Option<Plan> {
        let base = default_plan(system_key, model, self.global)?;
        if let Some(target) = rom_path.and_then(|path| self.game(path)) {
            return Some(apply_target(system_key, model, &base, target));
        }
        let sys_override = self
            .find_system(system_key)
            .or_else(|| canonical_system_key(system_key).and_then(|canonical| self.find_system(canonical)));
        match sys_override {
            Some(SystemOverride::Off) => Some(Plan {
                mode: InstallMode::Off,
                core: None,
                achievements: Achievements::None,
                support: base.support,
                required_bios: base.required_bios,
            }),
            Some(SystemOverride::Concrete(target)) => Some(apply_target(system_key, model, &base, target)),
            Some(SystemOverride::Auto) | None => Some(base),
        }
    }
}

fn parse_section(header: &str) -> Section {
    match header {
        "[general]" => Section::General,
        "[systems]" => Section::Systems,
        "[games]" => Section::Games,
        _ => Section::Unknown,
    }
}

fn insert_capped<Value>(entries: &mut Vec<(String, Value)>, key: String, value: Value, cap: usize) -> bool {
    match entries.binary_search_by(|(existing, _)| existing.as_str().cmp(key.as_str())) {
        Ok(at) => {
            entries[at].1 = value;
            true
        }
        Err(at) if entries.len() < cap => {
            entries.insert(at, (key, value));
            true
        }
        Err(_) => false,
    }
}

fn apply_target(system_key: &str, model: ConsoleModel, base: &Plan, target: &LaunchTarget) -> Plan {
    match target {
        LaunchTarget::Standalone(emu) => Plan {
            mode: InstallMode::Standalone(*emu),
            core: None,
            achievements: emu.achievements(),
            support: base.support,
            required_bios: base.required_bios,
        },
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } | LaunchTarget::RomFolder { core } => {
            let resolved_core = core
                .as_ref()
                .map(|name| Cow::Owned(name.clone()))
                .or_else(|| fallback_retroarch_core(system_key, model).map(Cow::Borrowed));
            match resolved_core {
                Some(core_name) => Plan {
                    mode: target.install_mode(),
                    core: Some(core_name),
                    achievements: Achievements::HardcoreAndSoftcore,
                    support: base.support,
                    required_bios: base.required_bios,
                },
                None => Plan {
                    mode: InstallMode::Off,
                    core: None,
                    achievements: Achievements::None,
                    support: base.support,
                    required_bios: base.required_bios,
                },
            }
        }
    }
}

/// Validates a lowercase ASCII system key.
pub fn is_valid_system_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    let Some(&first) = bytes.first() else { return false };
    bytes.len() <= MAX_SYSTEM_KEY_BYTES
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.iter().all(|&byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-'))
}

/// Validates a lowercase ASCII core identifier without path characters.
pub fn is_valid_core_key(core: &str) -> bool {
    let bytes = core.as_bytes();
    let Some(&first) = bytes.first() else { return false };
    bytes.len() <= MAX_CORE_KEY_BYTES
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.iter().all(|&byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Normalizes and case-folds a ROM path as a game key.
pub fn fold_rom_key(rom_path: &str) -> Option<String> {
    if rom_path.len() > MAX_ROM_KEY_BYTES || rom_path.chars().any(char::is_control) {
        return None;
    }
    let normalized = paths::normalize(rom_path).filter(|path| path != "/")?;
    let folded: String = paths::folded(&normalized).collect();
    (folded.len() <= MAX_ROM_KEY_BYTES).then_some(folded)
}

#[cfg(test)]
mod tests;
