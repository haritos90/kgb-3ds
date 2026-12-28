//! Attribute labels and widest values for title card columns.

use server::catalog;
use server::retroarch::System;
use server::time::{self, DateFormat};
use ui::Label;
use ui::model::{Attribute, CardType};
use ui::screens;

use super::file_form;
use crate::language;

/// The widest version, code and counts a cell takes.
const WIDEST_VERSION: &str = "63.63.15";
const WIDEST_CODE: &str = "WWWW";
const WIDEST_COUNT: u64 = 99;
const WIDEST_HOURS: u64 = 9999;
const WIDEST_MINUTES: &str = "59";
const WIDEST_LAUNCHES: u64 = 99_999;

/// The label of each attribute.
pub(in crate::nav::titles) fn label(attribute: Attribute) -> Label {
    match attribute {
        Attribute::Type => Label::FactType,
        Attribute::Form => Label::CardForm,
        Attribute::Via => Label::CardVia,
        Attribute::Runs => Label::CardRuns,
        Attribute::Base => Label::FilesPartBase,
        Attribute::Update => Label::FilesPartUpdate,
        Attribute::Dlc => Label::FilesPartDlc,
        Attribute::Publisher => Label::FactPublisher,
        Attribute::Code => Label::ReleaseCode,
        Attribute::Version => Label::FactVersion,
        Attribute::Latest => Label::ReleaseLatest,
        Attribute::PlayTime => Label::FactPlayTime,
        Attribute::ScreenTime => Label::FactScreenTime,
        Attribute::Launches => Label::FactLaunches,
        Attribute::Last => Label::FactLast,
        Attribute::Encryption => Label::CardEncryption,
    }
}

/// The types each card names.
fn types(card: CardType) -> &'static [Label] {
    match card {
        CardType::Game => &[Label::TitleTypeGame, Label::TitleTypeDemo, Label::TitleTypeUpdate, Label::TitleTypeDlc],
        CardType::Homebrew => &[Label::TitleTypeHomebrew],
        CardType::System => &[Label::TitleTypeSystem],
        CardType::Ds => &[Label::TitleTypeDsGame, Label::TitleTypeDsiware, Label::TitleTypeHomebrew],
        CardType::Gba => &[Label::TitleTypeGbaGame],
        CardType::Older => &[
            Label::PlatformNes,
            Label::PlatformSuperNes,
            Label::PlatformGameBoy,
            Label::PlatformGameBoyColor,
            Label::PlatformGameGear,
            Label::PlatformPcEngine,
            Label::TitleTypeVirtualConsole,
            Label::TitleTypeRetroGame,
        ],
    }
}

/// The forms each card names: installed titles, then files.
fn forms(card: CardType) -> Vec<String> {
    let titles = [Label::FormTitleSd, Label::FormTitleNand].map(language::string);
    let (cards, files): (&[Label], &[Label]) = match card {
        CardType::Game => (&[Label::StorageGameCard], &[]),
        CardType::Homebrew => (&[], &[Label::FormFile, Label::FormFirm]),
        CardType::Ds => (&[], &[Label::FormNds, Label::FormDsi]),
        CardType::Gba => (&[], &[Label::FormGba]),
        CardType::System | CardType::Older => (&[], &[]),
    };
    let files = files.iter().map(|form| file_form(*form));
    titles.into_iter().chain(cards.iter().map(|card| language::string(*card))).chain(files).collect()
}

/// The programs each card names under Via.
fn vias(card: CardType) -> &'static [Label] {
    match card {
        CardType::Homebrew => &[Label::FlagHomeMenu, Label::ViaHbLauncher, Label::ViaLuma, Label::ViaDsMode],
        CardType::Ds => &[Label::ViaDsMode, Label::ViaNdsBootstrap, Label::ViaTwlMenu],
        CardType::Gba => &[Label::ViaGbaMode, Label::ViaOpenAgbFirm],
        CardType::Older => &[Label::TitleTypeVirtualConsole, Label::ViaRedViper],
        CardType::Game | CardType::System => &[],
    }
}

/// The widest value `card` shows for `attribute`; columns hold still.
pub(super) fn widest(card: CardType, attribute: Attribute, date: DateFormat) -> String {
    let said = |labels: &[Label]| labels.iter().map(|label| language::string(*label)).collect::<Vec<_>>();
    let count = |n: u64| language::count(n);
    let texts = match attribute {
        Attribute::Type if card == CardType::Older => {
            said(types(card)).into_iter().chain(System::ALL.map(|system| language::string(system.name()))).collect()
        }
        Attribute::Type => said(types(card)),
        Attribute::Form => forms(card),
        Attribute::Via => said(vias(card)),
        Attribute::Runs => said(&[Label::RunsNative, Label::RunsEmulated]),
        Attribute::Base => said(&[Label::ValueNotInstalled]),
        Attribute::Update | Attribute::Version | Attribute::Latest => vec![WIDEST_VERSION.to_string()],
        Attribute::Dlc => {
            let total = format!("{}/{}", count(WIDEST_COUNT), count(WIDEST_COUNT));
            vec![catalog::dlc_status(total, 0, Some(1), |_| true)]
        }
        Attribute::Code => vec![WIDEST_CODE.to_string()],
        Attribute::PlayTime | Attribute::ScreenTime => {
            vec![language::fill(Label::PlayedHours, &[&count(WIDEST_HOURS), WIDEST_MINUTES])]
        }
        Attribute::Launches => vec![count(WIDEST_LAUNCHES)],
        Attribute::Last => time::each_month().map(|day| language::date(day, date)).collect(),
        Attribute::Encryption => said(&[Label::EncryptionDecrypted, Label::EncryptionEncrypted, Label::EncryptionSeed]),
        Attribute::Publisher => Vec::new(),
    };
    screens::card_widest(texts)
}
