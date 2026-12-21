//! Game files: rows, cards and properties.

use server::ds::twilight::Launcher;
use server::firm;
use server::homebrew::games::Holds;
use server::retroarch::System;
use server::roms::{Rom, RomKind};
use server::titles::title_type::TitleType;
use ui::Label;
use ui::model::{Attribute, Badge, CardType, CellValue, FactGroup, Pair, TitleDetail, TitleRow, Tone};

use super::card::{self, Offer};
use super::panel::{Look, NONE, fact};
use super::properties::{flagged, group, moment};
use super::{State, facts};
use crate::language;
use crate::nav::Frame;

/// `text`, a dash when empty.
fn or_none(text: &str) -> String {
    if text.is_empty() { NONE.to_string() } else { text.to_string() }
}

/// Such as "NDS", "DSi", "GBA" or "SNES".
fn form(rom: &Rom) -> Label {
    match rom.kind {
        RomKind::Gba => Label::FormGba,
        RomKind::Ds if rom.is_dsi_only => Label::FormDsi,
        RomKind::Ds => Label::FormNds,
        RomKind::Retro(system) => system.form(),
    }
}

/// An older system's; such files hold no code or save.
fn system(rom: &Rom) -> Option<System> {
    let RomKind::Retro(system) = rom.kind else { return None };
    Some(system)
}

/// The save's size, a dash without one.
fn save_size(rom: &Rom, show: impl Fn(u64) -> String) -> String {
    rom.save.as_ref().map_or_else(|| NONE.to_string(), |save| show(save.size))
}

/// Such as "USA", from the game code's last letter.
pub(super) fn region(rom: &Rom) -> String {
    server::region::label(None, Some(&rom.code)).unwrap_or_default()
}

/// A game file: its form, region and size.
pub(super) fn rom_row(rom: &Rom, look: &Look) -> TitleRow {
    TitleRow {
        icon: look.icon.clone(),
        name: rom.name().to_string(),
        badge: Some(Badge::Form(language::string(form(rom)))),
        detail: look.region.clone(),
        tone: Tone::Muted,
        size: language::size(rom.size),
    }
}

impl State {
    /// Whether a launcher of `holds` folders is on the card.
    fn has_launcher(&self, holds: Holds) -> bool {
        let releases = &self.cached.releases.releases;
        let keeps = |at: Option<usize>| {
            let release = at.and_then(|at| releases.get(at));
            release.is_some_and(|release| release.games.folders.iter().any(|folder| folder.holds == holds))
        };
        let firms = self.cached.firms.iter().map(|found| firm::release_of(releases, found));
        let files = self
            .cached
            .sourced
            .iter()
            .map(|found| releases.iter().position(|release| release.ids.contains(&found.title)));
        firms.chain(files).any(keeps)
    }

    /// Whether Launch would find TWiLight Menu++ installed.
    fn has_ds_launcher(&self, frame: &Frame) -> bool {
        let launcher = Launcher::find(&self.cached.releases.releases);
        launcher.is_some_and(|launcher| frame.app.plat.with_listed(|titles| launcher.installed(titles).is_some()))
    }

    /// `rom`'s launcher or core when installed, else its HOME icon's.
    fn rom_via(&self, frame: &Frame, rom: &Rom, icons: &[String]) -> CellValue {
        match rom.kind {
            RomKind::Gba => {
                self.has_launcher(Holds::GbaGames).then_some(Label::ViaOpenAgbFirm).map_or_else(card::dash, card::said)
            }
            RomKind::Ds if self.has_ds_launcher(frame) => card::said(Label::ViaTwlMenu),
            RomKind::Ds => (!icons.is_empty()).then_some(Label::ViaNdsBootstrap).map_or_else(card::dash, card::said),
            RomKind::Retro(system) => frame
                .app
                .plat
                .with_listed(|titles| system.installed(titles, &rom.path).map(|(core, _)| core.name))
                .map_or_else(card::dash, card::plain),
        }
    }

    /// A game file: what its header, banner and launcher tell.
    pub(super) fn rom_card(&self, frame: &Frame, rom: &Rom, icons: &[String]) -> TitleDetail {
        let via = self.rom_via(frame, rom, icons);
        // open_agb_firm uses GBA hardware; DS runs natively; older systems emulate.
        let (card, runs) = match rom.kind {
            RomKind::Gba => (CardType::Gba, (via != card::dash()).then_some(Label::RunsNative)),
            RomKind::Ds => (CardType::Ds, Some(Label::RunsNative)),
            RomKind::Retro(_) => (CardType::Older, Some(Label::RunsEmulated)),
        };
        let offer = Offer::new(card)
            .said(Attribute::Type, Some(facts::type_label(TitleType::of_rom(rom))))
            .with(Attribute::Form, card::plain(card::file_form(form(rom))))
            .with(Attribute::Via, via)
            .said(Attribute::Runs, runs)
            .with(Attribute::Publisher, card::plain(rom.publisher()))
            .with(Attribute::Code, card::plain(rom.code.clone()));
        let tags = card::tags(None, &self.current_look().region);
        TitleDetail { tags, ..offer.detail(rom.name().to_string(), frame.settings.date) }
    }
}

/// The forwarder titles that start the game, as one fact.
fn home_icons(icons: &[String]) -> Vec<Pair> {
    (!icons.is_empty()).then(|| fact(Label::FactHomeIcon, facts::listed(icons))).into_iter().collect()
}

/// Banner and header names, the file, save and icons.
pub(super) fn rom_groups(frame: &Frame, rom: &Rom, icons: &[String]) -> Vec<FactGroup> {
    if let Some(system) = system(rom) {
        return retro_groups(frame, rom, language::string(system.name()));
    }
    let names = rom.names.iter().flat_map(|names| {
        [
            fact(Label::FactShortName, or_none(&names.short_name)),
            fact(Label::FactLongName, or_none(&names.name)),
            fact(Label::FactPublisher, or_none(&names.publisher)),
        ]
    });
    let header = [
        fact(Label::FactInternalName, or_none(&rom.title)),
        fact(Label::FactType, language::string(facts::type_label(TitleType::of_rom(rom)))),
        fact(Label::FactGameCode, or_none(&rom.code)),
        fact(Label::FactRegion, or_none(&region(rom))),
    ];
    let package: Vec<Pair> = [
        fact(Label::FactFile, rom.path.clone()),
        fact(Label::FactSize, language::size(rom.size)),
        fact(Label::FactModified, moment(frame, rom.written)),
        fact(Label::FactSaveData, save_size(rom, language::size)),
        fact(Label::FactSaveFile, rom.save.as_ref().map_or_else(|| NONE.to_string(), |save| save.path.clone())),
    ]
    .into_iter()
    .chain(home_icons(icons))
    .collect();
    vec![
        group(Label::GroupTitle, names.chain(header).collect()),
        flagged(group(Label::GroupPackage, package), &[(Label::FactModified, rom.written)]),
    ]
}

/// An older system's game: its type, system and file.
fn retro_groups(frame: &Frame, rom: &Rom, system: String) -> Vec<FactGroup> {
    let title = vec![
        fact(Label::FactType, language::string(facts::type_label(TitleType::of_rom(rom)))),
        fact(Label::FactSystem, system),
    ];
    let package = vec![
        fact(Label::FactFile, rom.path.clone()),
        fact(Label::FactSize, language::size(rom.size)),
        fact(Label::FactModified, moment(frame, rom.written)),
    ];
    vec![
        group(Label::GroupTitle, title),
        flagged(group(Label::GroupPackage, package), &[(Label::FactModified, rom.written)]),
    ]
}
