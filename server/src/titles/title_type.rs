//! What a title is: game, DSiWare, homebrew and more.

use super::forwarder::{self, Target};
use super::{Family, rows};
use crate::catalog::{Class, Listed};
use crate::games::Facts;
use crate::homebrew::known::TWILIGHT_TITLE;
use crate::homebrew::{Release, standing};
use crate::platform::{Media, Starts};
use crate::roms::{Rom, RomKind};
use crate::title_id::{self, DEMO, DLC, DSIWARE, Kind, SYSTEM, UPDATE};
use crate::version::Version;

/// makerom's product code when a build names none.
const DEFAULT_PRODUCT_CODE: &str = "CTR-P-CTAP";
/// Nintendo's platforms, as a product code starts.
const PLATFORMS: [&[u8]; 2] = [b"CTR", b"KTR"];
/// Packaged and downloadable software.
const DISTRIBUTIONS: &[u8] = b"PN";

/// A title's type, as Properties names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleType {
    /// A 3DS game or application.
    Game,
    DsiWare,
    Homebrew,
    System,
    GameCard,
    VirtualConsole,
    Demo,
    /// An update without its game.
    Update,
    /// DLC without its game.
    Dlc,
    /// A DS game file.
    DsGame,
    /// A GBA game file.
    GbaGame,
    /// An older system's game file.
    RetroGame,
}

impl TitleType {
    /// `is_released` when Universal-DB lists the title.
    pub fn of(family: &Family, is_released: bool) -> TitleType {
        let lead = family.lead();
        let alone = lead.filter(|_| family.base.is_none()).map(|title| Kind::of(title.id));
        match title_id::high(family.id) {
            _ if lead.and_then(|title| title.media) == Some(Media::GameCard) => TitleType::GameCard,
            _ if alone == Some(Kind::Update) => TitleType::Update,
            _ if alone == Some(Kind::Dlc) => TitleType::Dlc,
            _ if title_id::is_system(family.id) => TitleType::System,
            _ if let Some(starts) = family.starts() => Self::of_starts(starts),
            DSIWARE => TitleType::DsiWare,
            DEMO => TitleType::Demo,
            _ => Self::of_application(family, is_released),
        }
    }

    /// A forwarder's or icon's game type.
    fn of_starts(starts: &Starts) -> TitleType {
        match forwarder::target(starts) {
            Target::Ds => TitleType::DsGame,
            Target::Gba => TitleType::GbaGame,
            Target::Retro(_) | Target::RetroOther => TitleType::RetroGame,
        }
    }

    /// A game file's type; DSi-only software is DSiWare.
    pub fn of_rom(rom: &Rom) -> TitleType {
        match rom.kind {
            RomKind::Gba => TitleType::GbaGame,
            RomKind::Ds if rom.is_homebrew => TitleType::Homebrew,
            RomKind::Retro(_) => TitleType::RetroGame,
            RomKind::Ds if rom.is_dsi_only => TitleType::DsiWare,
            RomKind::Ds => TitleType::DsGame,
        }
    }

    /// By the table's row, else Universal-DB or the product code.
    fn of_application(family: &Family, is_released: bool) -> TitleType {
        let product = family.lead().map_or("", |title| title.product.as_str());
        match family.table.as_ref().map(|row| row.kind) {
            Some(Listed::VirtualConsole) => TitleType::VirtualConsole,
            Some(Listed::Demo) => TitleType::Demo,
            Some(Listed::DsiWare) => TitleType::DsiWare,
            None if is_released || is_homebrew_code(product) => TitleType::Homebrew,
            Some(Listed::Game | Listed::Addon) | None => TitleType::Game,
        }
    }
}

/// Whose title: by the table, else its product code.
pub fn class(facts: &Facts, id: u64, product: &str) -> Class {
    facts.class(id).unwrap_or_else(|| match title_id::high(id) {
        SYSTEM => Class::System,
        _ if id == TWILIGHT_TITLE => Class::Homebrew,
        UPDATE | DLC | DSIWARE => Class::Game,
        _ if is_homebrew_code(product) => Class::Homebrew,
        _ => Class::Game,
    })
}

/// The installed version; none where 0 stands for no version.
pub fn installed_version(family: &Family) -> Option<Version> {
    family.file_version.or_else(|| title_version(family))
}

/// As `installed_version`; none where `release`'s number is not its version.
pub fn told_version(family: &Family, release: Option<&Release>) -> Option<Version> {
    installed_version(family).filter(|_| family.file_version.is_some() || release.is_none_or(standing::is_numbered))
}

/// The installed version the title itself tells.
fn title_version(family: &Family) -> Option<Version> {
    let version = rows::installed(family);
    let is_zero_unset = family.class == Class::Homebrew || family.kind() == Kind::DsiWare;
    if is_zero_unset { Version::of_app(version) } else { Some(Version::of_title(version)) }
}

/// `CTR-P-AMKE`: platform, P or N, four capitals or digits.
fn is_nintendo_code(code: &str) -> bool {
    let [platform @ .., b'-', distribution, b'-', first, second, third, fourth] = code.as_bytes() else { return false };
    let is_game_code =
        [first, second, third, fourth].iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    PLATFORMS.contains(&platform) && DISTRIBUTIONS.contains(distribution) && is_game_code
}

/// makerom's default, or any code not shaped as Nintendo's.
pub fn is_homebrew_code(code: &str) -> bool {
    !code.is_empty() && (code == DEFAULT_PRODUCT_CODE || !is_nintendo_code(code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Title;
    use crate::titles::{families as listed, known_families as families};

    const KART_LISTED: u64 = 0x0004_0000_0003_0600;
    const JUMPER_LAND: u64 = 0x0004_0000_0004_0800;
    const SKYGLIDER_DEMO: u64 = 0x0004_0000_0003_8100;
    const CALIFORNIA_SPORTS: u64 = 0x0004_8004_4B32_3245;
    const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
    const PLAZA: u64 = 0x0004_0010_0002_1800;
    const CHECKPOINT: u64 = 0x0004_0000_0BCF_FF00;

    fn title(id: u64, media: Media, product: &str) -> Title {
        Title { id, media: Some(media), product: product.into(), size: 1, ..Title::default() }
    }

    fn type_of(titles: &[Title], is_released: bool) -> TitleType {
        TitleType::of(&families(titles.to_vec())[0], is_released)
    }

    #[test]
    fn the_table_names_games_virtual_console_demos_and_dsiware() {
        let sd = |id| type_of(&[title(id, Media::Sd, "CTR-P-AMKJ")], false);
        assert_eq!(sd(KART_LISTED), TitleType::Game);
        assert_eq!(sd(JUMPER_LAND), TitleType::VirtualConsole);
        assert_eq!(sd(SKYGLIDER_DEMO), TitleType::Demo);
        assert_eq!(sd(0x0004_0002_0012_3400), TitleType::Demo);
        assert_eq!(type_of(&[title(CALIFORNIA_SPORTS, Media::Nand, "")], false), TitleType::DsiWare);
    }

    #[test]
    fn without_a_table_the_id_and_the_product_code_tell() {
        let found = |id, product| {
            let family = listed(vec![title(id, Media::Sd, product)], &Facts::default()).remove(0);
            (family.class, TitleType::of(&family, false))
        };
        let game = (Class::Game, TitleType::Game);
        assert_eq!([found(KART_LISTED, "CTR-P-AMKJ"), found(KART_LISTED, "")], [game; 2]);
        assert_eq!([found(JUMPER_LAND, "CTR-N-QAAE"), found(SKYGLIDER_DEMO, "CTR-N-QBBE")], [game; 2]);
        assert_eq!(found(CHECKPOINT, "CTR-P-CTAP"), (Class::Homebrew, TitleType::Homebrew));
        assert_eq!(found(CALIFORNIA_SPORTS, "TWL-N-K2ZE"), (Class::Game, TitleType::DsiWare));
        assert_eq!(found(TWILIGHT, ""), (Class::Homebrew, TitleType::DsiWare));
        assert_eq!(found(PLAZA, "CTR-N-HAAA"), (Class::System, TitleType::System));
        assert_eq!(found(0x0004_000E_0003_0600, "ftpd"), (Class::Game, TitleType::Update));
    }

    #[test]
    fn dsiware_homebrew_stays_dsiware() {
        assert_eq!(type_of(&[title(TWILIGHT, Media::Nand, "")], true), TitleType::DsiWare);
    }

    #[test]
    fn system_titles_and_cards_go_by_place() {
        assert_eq!(type_of(&[title(PLAZA, Media::Nand, "CTR-N-HAAA")], false), TitleType::System);
        assert_eq!(type_of(&[title(KART_LISTED, Media::GameCard, "CTR-P-AMKJ")], false), TitleType::GameCard);
    }

    #[test]
    fn an_update_or_dlc_alone_says_so() {
        let update = title(0x0004_000E_0003_0600, Media::Sd, "CTR-U-AMKJ");
        let dlc = title(0x0004_008C_0003_0600, Media::Sd, "CTR-M-AMKJ");
        assert_eq!(type_of(std::slice::from_ref(&update), false), TitleType::Update);
        assert_eq!(type_of(std::slice::from_ref(&dlc), false), TitleType::Dlc);
        assert_eq!(type_of(&[dlc, update.clone()], false), TitleType::Update);
        assert_eq!(type_of(&[update, title(KART_LISTED, Media::Sd, "CTR-P-AMKJ")], false), TitleType::Game);
    }

    #[test]
    fn unlisted_apps_are_homebrew_by_release_or_code() {
        let unlisted = |product, is_released| type_of(&[title(CHECKPOINT, Media::Sd, product)], is_released);
        assert_eq!(unlisted("CTR-P-ABCE", true), TitleType::Homebrew);
        assert_eq!(unlisted("CTR-H-HUB3", false), TitleType::Homebrew);
        assert_eq!(unlisted("CTR-P-CTAP", false), TitleType::Homebrew);
        assert_eq!(unlisted("ftpd", false), TitleType::Homebrew);
        assert_eq!(unlisted("CTR-P-ABCE", false), TitleType::Game);
        assert_eq!(unlisted("", false), TitleType::Game);
    }

    #[test]
    fn version_zero_is_none_for_homebrew_and_dsiware() {
        let at = |id, version| {
            let family = &families(vec![Title { version, ..title(id, Media::Sd, "") }])[0];
            installed_version(family).map(|found| found.to_string())
        };
        assert_eq!(at(CHECKPOINT, 0), None);
        assert_eq!(at(TWILIGHT, 0), None);
        assert_eq!(at(CALIFORNIA_SPORTS, 0), None);
        assert_eq!(at(CHECKPOINT, 5 << 10 | 2 << 4).as_deref(), Some("5.2.0"));
        assert_eq!(at(TWILIGHT, 1 << 8).as_deref(), Some("0.16.0"));
        assert_eq!(at(KART_LISTED, 0).as_deref(), Some("0.0.0"));
    }

    #[test]
    fn product_codes_follow_nintendo_s_shape() {
        for code in ["CTR-P-AMKE", "CTR-N-JRBP", "KTR-P-BNEE", "CTR-P-A2ZJ"] {
            assert!(is_nintendo_code(code) && !is_homebrew_code(code), "{code}");
        }
        for code in ["CTR-3D-SHEL", "CTR-H-HUB3", "CTR-P-CTAP", "CTR-P-abce", "TWL-P-ABCE", "CTR-P-ABC", "ftpd"] {
            assert!(is_homebrew_code(code), "{code}");
        }
        assert!(!is_homebrew_code(""));
    }

    #[test]
    fn forwarders_and_icons_classify_by_their_target_system() {
        use crate::platform::{CoreInfo, CoreMode, Runner, Starts};
        let with = |product: &str, starts: Starts| {
            let icon =
                Title { starts: Some(std::sync::Arc::new(starts)), ..title(0x0004_0000_0931_0000, Media::Sd, product) };
            let family = listed(vec![icon], &Facts::default()).remove(0);
            (family.class, TitleType::of(&family, false))
        };
        let gbc = Starts {
            path: "/roms/gb/Pocket Lantern.gbc".into(),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(1), mode: CoreMode::Own }),
            ..Starts::default()
        };
        let gba = Starts { path: "/gba/Green Gem.gba".into(), ..Starts::default() };
        let ds = Starts { path: "/roms/nds/Star Racer.nds".into(), ..Starts::default() };
        let vb = Starts { runner: Runner::RedViper, ..Starts::default() };
        assert_eq!(with("CTR-H-GB9AC3", gbc), (Class::Game, TitleType::RetroGame));
        assert_eq!(with("CTR-H-GBA001", gba), (Class::Game, TitleType::GbaGame));
        assert_eq!(with("CTR-H-NDS001", ds), (Class::Game, TitleType::DsGame));
        assert_eq!(with("CTR-P-CTAP", vb), (Class::Game, TitleType::RetroGame));
    }
}
