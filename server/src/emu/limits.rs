//! HOME Menu 300-title and 40-DSiWare slot budget and offload filter.

use super::StandaloneEmu;
use crate::catalog;
use crate::homebrew::known::TWILIGHT_TITLE;
use crate::paths;
use crate::platform::{CoreInfo, CoreMode, Media, Runner, Title};
use crate::retroarch::System;
use crate::title_id::{self, DEMO, GAME, Kind};
use crate::titles::dsiware;

pub const HOME_MENU_LIMIT: usize = 300;
pub const HOME_MENU_NEAR: usize = 290;
pub const DSIWARE_LIMIT: usize = dsiware::HOME_MENU_LIMIT;
pub const DSIWARE_NEAR: usize = 36;

const _: () = assert!(DSIWARE_LIMIT == 40);

/// RetroArch frontend and core unique ID range (`0xBAC00..=0xBACFF`).
const RETROARCH_UNIQUE_START: u32 = 0xBAC00;
const RETROARCH_UNIQUE_END: u32 = 0xBACFF;
const UNIQUE_SHIFT: u32 = 8;
const UNIQUE_MASK: u32 = 0xF_FFFF;

/// Pressure level against a HOME Menu slot limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Normal,
    Near,
    Full,
    Over,
}

/// Slot usage before and after a proposed batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    pub now: usize,
    pub after: usize,
    pub limit: usize,
    pub near: usize,
}

impl Count {
    pub fn now_level(self) -> Level {
        level_of(self.now, self.near, self.limit)
    }

    pub fn after_level(self) -> Level {
        level_of(self.after, self.near, self.limit)
    }

    pub fn exceeds(self) -> bool {
        self.after > self.limit
    }

    pub fn is_near_or_above(self) -> bool {
        self.after >= self.near
    }

    pub fn free_now(self) -> usize {
        self.limit.saturating_sub(self.now)
    }

    pub fn free_after(self) -> usize {
        self.limit.saturating_sub(self.after)
    }
}

/// Combined HOME Menu and DSiWare slot budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub home: Count,
    pub dsiware: Count,
}

impl Budget {
    pub fn level_now(self) -> Level {
        self.home.now_level().max(self.dsiware.now_level())
    }

    pub fn level_after(self) -> Level {
        self.home.after_level().max(self.dsiware.after_level())
    }

    pub fn needs_warning(self) -> bool {
        self.home.exceeds() || self.dsiware.exceeds()
    }

    pub fn needs_offload_hint(self) -> bool {
        self.home.is_near_or_above() || self.dsiware.is_near_or_above()
    }
}

/// One incoming installation item evaluated against slot limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incoming {
    Title(u64),
    RomFolder,
    Ticket,
}

/// How an installed title packages its game content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packaging {
    RomOutsideIcon,
    RomOutsideForwarder,
    RomInside,
    VirtualConsole,
    EmulatorApp,
    NativeTitle,
}

/// Installed title metadata inspected for safe offloading.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub title: &'a Title,
    pub packaging: Packaging,
    pub has_backing_rom: bool,
}

/// A title verified safe to offload to a ROM folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OffloadCandidate<'a> {
    pub title_id: u64,
    pub media: Media,
    pub rom_path: &'a str,
    pub frees_dsiware: bool,
}

pub fn level_of(value: usize, near: usize, limit: usize) -> Level {
    if value > limit {
        Level::Over
    } else if value == limit {
        Level::Full
    } else if value >= near {
        Level::Near
    } else {
        Level::Normal
    }
}

/// Whether `id` is an SD base app counted toward 300.
pub fn is_home_base_id(id: u64) -> bool {
    Kind::of(id) == Kind::Game && !title_id::is_system(id)
}

/// Whether installed `title` occupies one of 300 SD slots.
pub fn is_home_installed(title: &Title) -> bool {
    title.media == Some(Media::Sd) && is_home_base_id(title.id)
}

fn is_dsiware_installed(title: &Title) -> bool {
    title.media == Some(Media::Nand) && Kind::of(title.id) == Kind::DsiWare
}

/// Whether `title` occupies one of 40 NAND DSiWare slots.
pub fn is_dsiware_slot(title: &Title) -> bool {
    is_dsiware_installed(title)
}

/// Computes HOME Menu and DSiWare counts before and after `incoming`.
#[optimize(size)]
pub fn budget(titles: &[Title], incoming: &[Incoming]) -> Budget {
    let mut home_ids: Vec<u64> = titles.iter().filter(|title| is_home_installed(title)).map(|title| title.id).collect();
    home_ids.sort_unstable();
    home_ids.dedup();
    let home_now = home_ids.len();

    let mut dsiware_incoming = Vec::new();
    for &item in incoming {
        let Incoming::Title(id) = item else { continue };
        if is_home_base_id(id) {
            home_ids.push(id);
        }
        if Kind::of(id) == Kind::DsiWare {
            dsiware_incoming.push(id);
        }
    }
    home_ids.sort_unstable();
    home_ids.dedup();
    let home_after = home_ids.len();

    let dsiware_counts = dsiware::count(titles, &dsiware_incoming).unwrap_or(dsiware::Count { now: 0, after: 0 });
    Budget {
        home: Count { now: home_now, after: home_after, limit: HOME_MENU_LIMIT, near: HOME_MENU_NEAR },
        dsiware: Count {
            now: dsiware_counts.now,
            after: dsiware_counts.after,
            limit: DSIWARE_LIMIT,
            near: DSIWARE_NEAR,
        },
    }
}

/// Computes budget for incoming title IDs directly.
pub fn budget_for_ids(titles: &[Title], incoming_ids: &[u64]) -> Budget {
    let incoming: Vec<Incoming> = incoming_ids.iter().copied().map(Incoming::Title).collect();
    budget(titles, &incoming)
}

fn is_retroarch_app(title: &Title) -> bool {
    if title_id::high(title.id) != GAME {
        return false;
    }
    let unique = (title_id::low(title.id) >> UNIQUE_SHIFT) & UNIQUE_MASK;
    let in_range = (RETROARCH_UNIQUE_START..=RETROARCH_UNIQUE_END).contains(&unique);
    let in_table = System::ALL.iter().flat_map(|system| system.cores()).any(|core| core.title_id() == title.id);
    in_range || in_table
}

fn is_valid_rom_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.ends_with('/')
        && !path.split('/').any(|part| matches!(part, "." | ".."))
        && paths::normalize(path).is_some_and(|normalized| normalized != "/" && !paths::name(&normalized).is_empty())
}

/// Whether `candidate` can safely offload to a ROM folder.
#[optimize(size)]
pub fn is_offload_eligible(candidate: &Candidate<'_>) -> bool {
    let is_rom_outside = matches!(candidate.packaging, Packaging::RomOutsideIcon | Packaging::RomOutsideForwarder);
    let title = candidate.title;
    let starts_ok = title
        .starts
        .as_deref()
        .is_some_and(|starts| starts.card_path().is_some_and(is_valid_rom_path) && starts.is_there != Some(false));
    let on_home_pool = is_home_installed(title) || is_dsiware_installed(title);
    let is_standalone = StandaloneEmu::ALL.iter().any(|emu| emu.matches_id(title.id));
    let protected = title.id == title_id::OWN
        || title.id == TWILIGHT_TITLE
        || title_id::high(title.id) == DEMO
        || title_id::is_system(title.id)
        || catalog::is_system_app(title.id)
        || is_standalone
        || is_retroarch_app(title);
    is_rom_outside && candidate.has_backing_rom && starts_ok && on_home_pool && !protected
}

/// Deterministic list of titles safe to offload off HOME Menu.
#[optimize(size)]
pub fn offload_candidates<'a>(items: &[Candidate<'a>]) -> Vec<OffloadCandidate<'a>> {
    let mut found: Vec<OffloadCandidate<'a>> = items
        .iter()
        .filter(|candidate| is_offload_eligible(candidate))
        .filter_map(|candidate| {
            let media = candidate.title.media?;
            let rom_path = candidate.title.starts.as_deref()?.card_path()?;
            let frees_dsiware = is_dsiware_installed(candidate.title);
            Some(OffloadCandidate { title_id: candidate.title.id, media, rom_path, frees_dsiware })
        })
        .collect();
    for mut index in 1..found.len() {
        while index > 0 {
            let (prev, curr) = (&found[index - 1], &found[index]);
            let ordered = curr
                .frees_dsiware
                .cmp(&prev.frees_dsiware)
                .then_with(|| prev.title_id.cmp(&curr.title_id))
                .then_with(|| prev.rom_path.cmp(curr.rom_path));
            if ordered.is_le() {
                break;
            }
            found.swap(index - 1, index);
            index -= 1;
        }
    }
    found.dedup_by(|left, right| left.title_id == right.title_id && left.media == right.media);
    found
}

/// Classifies how installed `title` packages its content.
#[optimize(size)]
pub fn packaging_of(title: &Title) -> Packaging {
    if let Some(starts) = title.starts.as_deref() {
        return match (&starts.runner, starts.card_path()) {
            (Runner::Core(CoreInfo { mode: CoreMode::Own, .. }), Some(_)) => Packaging::RomOutsideIcon,
            (Runner::Core(CoreInfo { mode: CoreMode::Shared, .. }) | Runner::Card, Some(_)) => {
                Packaging::RomOutsideForwarder
            }
            _ => Packaging::RomInside,
        };
    }
    if StandaloneEmu::ALL.iter().any(|emu| emu.matches_id(title.id)) || is_retroarch_app(title) {
        Packaging::EmulatorApp
    } else {
        Packaging::NativeTitle
    }
}

/// Deterministic offload candidates directly from listed `titles`.
#[optimize(size)]
pub fn offload_candidates_of(titles: &[Title]) -> Vec<OffloadCandidate<'_>> {
    let items: Vec<Candidate<'_>> = titles
        .iter()
        .map(|title| Candidate {
            title,
            packaging: packaging_of(title),
            has_backing_rom: title.starts.as_deref().is_some_and(|starts| starts.is_there == Some(true)),
        })
        .collect();
    offload_candidates(&items)
}

#[cfg(test)]
mod tests;
