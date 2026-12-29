//! Forward-compatible INI preferences for emulator launch overrides.

use std::borrow::Cow;
use std::io;
use std::sync::Mutex;

use super::{
    Achievements, ConsoleModel, GlobalDefault, InstallMode, Plan, StandaloneEmu, canonical_system_key, default_plan,
    fallback_retroarch_core,
};
use crate::card::{self, app_path, dirs};
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;

pub const PREFS_FILE: &str = app_path!("/emu.ini");
pub const MAX_SYSTEM_OVERRIDES: usize = 64;
pub const MAX_GAME_OVERRIDES: usize = 512;

const PREFS_BYTES_MAX: u64 = 64 << 10;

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
    #[optimize(size)]
    pub fn parse(value: &str) -> Option<LaunchTarget> {
        let (head, rest) = value.split_once(':').map_or((value, None), |(head, tail)| (head, Some(tail)));
        if head == "standalone" {
            return StandaloneEmu::parse(rest?).map(LaunchTarget::Standalone);
        }
        let core = match rest {
            None => None,
            Some(name) if is_valid_core_key(name) => Some(name.into()),
            Some(_) => return None,
        };
        match head {
            "home_icon" => Some(LaunchTarget::HomeIcon { core }),
            "shared_core" => Some(LaunchTarget::SharedCoreIcon { core }),
            "rom_folder" => Some(LaunchTarget::RomFolder { core }),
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

    #[optimize(size)]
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

    #[optimize(size)]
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
    #[optimize(size)]
    pub fn parse(text: &str) -> Prefs {
        let mut prefs = Prefs::default();
        let mut section = Section::None;
        let body = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
        for line in body.lines().take(MAX_PARSE_LINES) {
            if line.chars().any(is_forbidden_line_char) {
                continue;
            }
            let trimmed = trim_ascii_ws(line);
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
                if trim_ascii_ws(key) == "global"
                    && let Some(mode) = GlobalDefault::parse(trim_ascii_ws(value))
                {
                    self.global = mode;
                }
            }
            Section::Systems => {
                let Some((key, value)) = line.split_once('=') else { return };
                if let Some(setting) = SystemOverride::parse(trim_ascii_ws(value)) {
                    self.set_system(trim_ascii_ws(key), setting);
                }
            }
            Section::Games => {
                // Split on last `=` so ROM names may contain `=`.
                let Some((key, value)) = line.rsplit_once('=') else { return };
                if let Some(target) = LaunchTarget::parse(trim_ascii_ws(value)) {
                    self.set_game(trim_ascii_ws(key), target);
                }
            }
            Section::None | Section::Unknown => {}
        }
    }

    /// Formats deterministic LF-terminated INI with sorted keys.
    #[optimize(size)]
    pub fn format(&self) -> String {
        let mut out = String::new();
        out.push_str("[general]\nglobal = ");
        out.push_str(self.global.as_str());
        out.push('\n');
        if !self.systems.is_empty() {
            out.push_str("\n[systems]\n");
            for (key, setting) in &self.systems {
                out.push_str(key);
                out.push_str(" = ");
                setting.write_to(&mut out);
                out.push('\n');
            }
        }
        if !self.games.is_empty() {
            out.push_str("\n[games]\n");
            for (key, target) in &self.games {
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
        let key = normalized_system_key(system_key);
        let at = self.systems.binary_search_by(|(existing, _)| existing.as_str().cmp(key)).ok()?;
        Some(&self.systems[at].1)
    }

    #[optimize(size)]
    pub fn set_system(&mut self, system_key: &str, setting: SystemOverride) -> bool {
        if !is_valid_system_key(system_key) || !setting.is_valid() {
            return false;
        }
        let key = normalized_system_key(system_key);
        insert_capped(&mut self.systems, key.to_string(), setting, MAX_SYSTEM_OVERRIDES)
    }

    pub fn clear_system(&mut self, system_key: &str) -> bool {
        let key = normalized_system_key(system_key);
        match self.systems.binary_search_by(|(existing, _)| existing.as_str().cmp(key)) {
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

    /// Number of per-system entries set to anything other than `Auto`.
    pub fn custom_system_count(&self) -> usize {
        self.systems.iter().filter(|(_, setting)| *setting != SystemOverride::Auto).count()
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
    #[optimize(size)]
    pub fn resolve(&self, system_key: &str, rom_path: Option<&str>, model: ConsoleModel) -> Option<Plan> {
        let base = default_plan(system_key, model, self.global)?;
        if let Some(target) = rom_path.and_then(|path| self.game(path)) {
            return Some(apply_target(system_key, model, &base, target));
        }
        match self.find_system(system_key) {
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
    let (mode, core, achievements) = match target {
        LaunchTarget::Standalone(emu) => (InstallMode::Standalone(*emu), None, emu.achievements()),
        LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } | LaunchTarget::RomFolder { core } => {
            let resolved = core
                .as_ref()
                .map(|name| Cow::Owned(name.clone()))
                .or_else(|| fallback_retroarch_core(system_key, model).map(Cow::Borrowed));
            match resolved {
                Some(name) => (target.install_mode(), Some(name), Achievements::HardcoreAndSoftcore),
                None => (InstallMode::Off, None, Achievements::None),
            }
        }
    };
    Plan { mode, core, achievements, support: base.support, required_bios: base.required_bios }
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

fn trim_ascii_ws(text: &str) -> &str {
    text.trim_matches([' ', '\t'])
}

fn normalized_system_key(key: &str) -> &str {
    canonical_system_key(key).unwrap_or(key)
}

fn is_forbidden_format(letter: char) -> bool {
    matches!(
        letter,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

fn is_forbidden_line_char(letter: char) -> bool {
    (letter.is_control() && letter != '\t') || is_forbidden_format(letter)
}

/// Normalizes and case-folds a ROM path as a game key.
pub fn fold_rom_key(rom_path: &str) -> Option<String> {
    if rom_path.len() > MAX_ROM_KEY_BYTES
        || rom_path.chars().any(|letter| letter.is_control() || is_forbidden_format(letter))
    {
        return None;
    }
    let normalized = paths::normalize(rom_path).filter(|path| path != "/")?;
    let folded: String = paths::folded(&normalized).collect();
    (folded.len() <= MAX_ROM_KEY_BYTES).then_some(folded)
}

static FILE_LOCK: Mutex<()> = Mutex::new(());

#[optimize(size)]
fn load_unlocked(fs: &dyn Fs) -> io::Result<Prefs> {
    match card::read_kept(fs, PREFS_FILE, PREFS_BYTES_MAX) {
        Ok(bytes) => {
            let text = str::from_utf8(&bytes).map_err(|_| Failure::InvalidData.io(io::ErrorKind::InvalidData))?;
            Ok(Prefs::parse(text))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Prefs::default()),
        Err(error) => Err(error),
    }
}

#[optimize(size)]
fn save_unlocked(fs: &dyn Fs, prefs: &Prefs) -> io::Result<()> {
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, PREFS_FILE, prefs.format().as_bytes())
}

/// Reads `/3ds/kgb/emu.ini`, returning defaults when absent.
#[optimize(size)]
pub fn load(fs: &dyn Fs) -> io::Result<Prefs> {
    let _guard = FILE_LOCK.locked();
    load_unlocked(fs)
}

/// Atomically writes `prefs` to `/3ds/kgb/emu.ini`.
#[optimize(size)]
pub fn save(fs: &dyn Fs, prefs: &Prefs) -> io::Result<()> {
    let _guard = FILE_LOCK.locked();
    save_unlocked(fs, prefs)
}

/// Atomically updates one game target in `/3ds/kgb/emu.ini`.
#[optimize(size)]
pub fn set_game(fs: &dyn Fs, rom_path: &str, target: LaunchTarget) -> io::Result<Prefs> {
    let _guard = FILE_LOCK.locked();
    let mut prefs = load_unlocked(fs).unwrap_or_default();
    if !prefs.set_game(rom_path, target) {
        return Err(Failure::InvalidRequest.io(io::ErrorKind::InvalidInput));
    }
    save_unlocked(fs, &prefs)?;
    Ok(prefs)
}

#[cfg(test)]
mod tests;
