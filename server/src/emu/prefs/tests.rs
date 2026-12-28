use std::fmt::Write as _;

use super::*;
use crate::emu::{Achievements, Support};
use crate::platform::Fs;

#[test]
fn parses_formats_and_round_trips_deterministically_with_lf() {
    let mut prefs = Prefs { global: GlobalDefault::SharedCoreIcon, ..Prefs::default() };
    assert!(prefs.set_system("snes", SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds))));
    assert!(prefs.set_system("gb", SystemOverride::Concrete(LaunchTarget::HomeIcon { core: Some("gambatte".into()) })));
    assert!(prefs.set_system("pce", SystemOverride::Off));
    assert!(prefs.set_system("nes", SystemOverride::Auto));
    assert!(prefs.set_game("/roms/SNES/Cinder Run.SFC", LaunchTarget::RomFolder { core: Some("snes9x2010".into()) }));
    assert!(prefs.set_game("/roms/gb/Pebble=Quest.gb", LaunchTarget::HomeIcon { core: None }));

    let formatted = prefs.format();
    assert!(!formatted.contains('\r'));
    assert_eq!(
        formatted,
        "[general]\nglobal = shared_core\n\n[systems]\ngb = home_icon:gambatte\nnes = auto\npce = off\nsnes = standalone:snes9x_3ds\n\n[games]\n/roms/gb/pebble=quest.gb = home_icon\n/roms/snes/cinder run.sfc = rom_folder:snes9x2010\n"
    );
    assert_eq!(Prefs::parse(&formatted), prefs);
}

#[test]
fn ignores_unknown_sections_keys_values_and_rejects_bad_input() {
    let text = "\u{FEFF}\r\n\
# comment line\r\n\
; another comment\r\n\
orphan = rom_folder\r\n\
[general]\r\n\
future_flag = yes\r\n\
global = rom_folder\r\n\
global = future_mode\r\n\
[future_v9]\r\n\
snes = off\r\n\
[systems]\r\n\
bad/sys = off\r\n\
UPPER = off\r\n\
snes = home_icon:../evil\r\n\
nes = home_icon:bad core\r\n\
gb = standalone:unknown_emu\r\n\
pce = future_mode\r\n\
md = shared_core:picodrive\r\n\
ctrl\x07 = off\r\n\
[games]\r\n\
/../escape.gb = home_icon:gambatte\r\n\
/roms/gb/bad\x00name.gb = home_icon:gambatte\r\n\
/roms/gb/Lantern Field.gb = home_icon:BadUpper\r\n\
/roms/GB/Pebble ß.GB = standalone:gameyob\r\n";

    let prefs = Prefs::parse(text);
    assert_eq!(prefs.global, GlobalDefault::RomFolder);
    assert_eq!(prefs.system_count(), 1);
    assert_eq!(
        prefs.system("md"),
        SystemOverride::Concrete(LaunchTarget::SharedCoreIcon { core: Some("picodrive".into()) })
    );
    assert_eq!(prefs.system("snes"), SystemOverride::Auto);
    assert_eq!(prefs.game_count(), 1);
    assert_eq!(prefs.game("/roms/gb/pebble ss.gb"), Some(&LaunchTarget::Standalone(StandaloneEmu::GameYob)));

    assert!(!is_valid_core_key(""));
    assert!(!is_valid_core_key("../gambatte"));
    assert!(!is_valid_core_key("Gambatte"));
    assert!(!is_valid_core_key("bad\tcore"));
    assert!(is_valid_core_key("snes9x2005_plus"));
    assert_eq!(fold_rom_key("/roms/GB/Pebble ß.gb").as_deref(), Some("/roms/gb/pebble ss.gb"));
    assert_eq!(fold_rom_key("/../bad.gb"), None);
}

#[test]
fn enforces_bounded_entry_caps_on_oversized_inputs() {
    let mut text = String::from("[general]\nglobal = home_icon\n[systems]\n");
    for n in 0..(MAX_SYSTEM_OVERRIDES + 20) {
        writeln!(text, "sys{n} = off").unwrap();
    }
    text.push_str("[games]\n");
    for n in 0..(MAX_GAME_OVERRIDES + 40) {
        writeln!(text, "/roms/gb/game_{n}.gb = rom_folder:gambatte").unwrap();
    }
    let prefs = Prefs::parse(&text);
    assert_eq!(prefs.system_count(), MAX_SYSTEM_OVERRIDES);
    assert_eq!(prefs.game_count(), MAX_GAME_OVERRIDES);
}

#[test]
fn resolve_follows_per_game_then_per_system_then_hardware_default() {
    let mut prefs = Prefs { global: GlobalDefault::RomFolder, ..Prefs::default() };
    assert!(prefs.set_system("snes", SystemOverride::Off));
    assert!(
        prefs.set_system("a2600", SystemOverride::Concrete(LaunchTarget::HomeIcon { core: Some("stella".into()) }))
    );
    assert!(prefs.set_game("/roms/snes/Cinder Run.sfc", LaunchTarget::HomeIcon { core: Some("snes9x2005".into()) }));

    // Per-game override beats per-system Off.
    let game_plan = prefs.resolve("snes", Some("/roms/SNES/cinder run.SFC"), ConsoleModel::Old3ds).unwrap();
    assert_eq!((game_plan.mode, game_plan.core_key()), (InstallMode::HomeIcon, Some("snes9x2005")));
    assert_eq!(game_plan.achievements, Achievements::HardcoreAndSoftcore);

    // Per-system Off applies to other SNES games.
    let other_snes = prefs.resolve("snes", Some("/roms/snes/Other.sfc"), ConsoleModel::New3ds).unwrap();
    assert_eq!((other_snes.mode, other_snes.core_key()), (InstallMode::Off, None));
    assert_eq!(other_snes.achievements, Achievements::None);

    // Alias lookup finds canonical per-system override.
    let a26 = prefs.resolve("a26", None, ConsoleModel::Old3ds).unwrap();
    assert_eq!((a26.mode, a26.core_key()), (InstallMode::HomeIcon, Some("stella")));

    // RetroArch follows global; hardware standalones stay standalone.
    let gb = prefs.resolve("gb", None, ConsoleModel::Old3ds).unwrap();
    assert_eq!((gb.mode, gb.core_key()), (InstallMode::RomFolder, Some("gambatte")));
    let vb = prefs.resolve("vb", None, ConsoleModel::New3ds).unwrap();
    assert_eq!(vb.mode, InstallMode::Standalone(StandaloneEmu::RedViper));
    let pce_old = prefs.resolve("pce", None, ConsoleModel::Old3ds).unwrap();
    assert_eq!(pce_old.mode, InstallMode::Standalone(StandaloneEmu::TemperPce));

    // Unsupported hardware status stays visible on Old 3DS.
    let psx_old = prefs.resolve("psx", None, ConsoleModel::Old3ds).unwrap();
    assert_eq!((psx_old.mode, psx_old.support), (InstallMode::Off, Support::UnsupportedOnOld3ds));

    // Coreless RetroArch override on N64 resolves to Off cleanly.
    assert!(prefs.set_system("n64", SystemOverride::Concrete(LaunchTarget::HomeIcon { core: None })));
    let n64_no_core = prefs.resolve("n64", None, ConsoleModel::New3ds).unwrap();
    assert_eq!((n64_no_core.mode, n64_no_core.core_key()), (InstallMode::Off, None));

    // Clear and remove restore fallback behavior.
    assert!(prefs.clear_system("snes"));
    assert!(prefs.remove_game("/roms/snes/cinder run.sfc"));
    let restored = prefs.resolve("snes", Some("/roms/snes/Cinder Run.sfc"), ConsoleModel::Old3ds).unwrap();
    assert_eq!(restored.mode, InstallMode::Standalone(StandaloneEmu::Snes9x3ds));
    assert_eq!(restored.achievements, Achievements::SoftcoreOnly);
    assert_eq!(prefs.resolve("unknown", None, ConsoleModel::New3ds), None);
}

#[test]
fn canonicalizes_system_key_aliases_consistently() {
    let mut prefs = Prefs::default();
    assert!(prefs.set_system("a26", SystemOverride::Off));
    assert_eq!(prefs.system_count(), 1);
    assert_eq!(prefs.system("a26"), SystemOverride::Off);
    assert_eq!(prefs.system("a2600"), SystemOverride::Off);
    assert_eq!(prefs.resolve("a2600", None, ConsoleModel::New3ds).unwrap().mode, InstallMode::Off);
    assert_eq!(prefs.resolve("a26", None, ConsoleModel::New3ds).unwrap().mode, InstallMode::Off);

    // Updating via canonical key replaces the same single entry.
    let target = LaunchTarget::HomeIcon { core: Some("stella".into()) };
    assert!(prefs.set_system("a2600", SystemOverride::Concrete(target.clone())));
    assert_eq!(prefs.system_count(), 1);
    assert_eq!(prefs.system("a26"), SystemOverride::Concrete(target));
    assert!(prefs.clear_system("a26"));
    assert_eq!(prefs.system_count(), 0);
    assert_eq!(prefs.resolve("a2600", None, ConsoleModel::New3ds).unwrap().mode, InstallMode::HomeIcon);

    // Parse deduplicates aliases and preserves unknown future keys.
    let parsed =
        Prefs::parse("[systems]\na78 = off\na7800 = auto\nmin = off\nsg1000 = off\nfbneo = off\ncoleco = off\n");
    assert_eq!(parsed.system_count(), 5);
    assert_eq!(parsed.system("a78"), SystemOverride::Auto);
    assert_eq!(parsed.system("pokemini"), SystemOverride::Off);
    assert_eq!(parsed.system("sg"), SystemOverride::Off);
    assert_eq!(parsed.system("arcade"), SystemOverride::Off);
    assert_eq!(parsed.system("coleco"), SystemOverride::Off);
    assert_eq!(Prefs::parse(&parsed.format()), parsed);
}

#[test]
fn round_trips_trailing_unicode_whitespace_and_handles_tabs() {
    let mut prefs = Prefs::default();
    assert!(prefs.set_game("/roms/gb/Pebble\u{3000}", LaunchTarget::HomeIcon { core: None }));
    assert!(prefs.set_game("/roms/gb/Lantern\u{00A0}", LaunchTarget::RomFolder { core: Some("gambatte".into()) }));
    let formatted = prefs.format();
    assert_eq!(Prefs::parse(&formatted), prefs);

    let tabbed = "\t[general]\t\n\tglobal\t=\trom_folder\t\n\t[systems]\t\n\ta26\t=\toff\t\n\t[games]\t\n\t/roms/gb/Pebble Quest.gb\t=\thome_icon:gambatte\t\n";
    let parsed = Prefs::parse(tabbed);
    assert_eq!(parsed.global, GlobalDefault::RomFolder);
    assert_eq!(parsed.system("a2600"), SystemOverride::Off);
    assert_eq!(
        parsed.game("/roms/gb/pebble quest.gb"),
        Some(&LaunchTarget::HomeIcon { core: Some("gambatte".into()) })
    );
    assert_eq!(fold_rom_key("/roms/gb/bad\tname.gb"), None);
}

#[test]
fn rejects_unicode_bidi_invisible_format_and_line_separators() {
    let forbidden = [
        '\u{061C}', '\u{200B}', '\u{200D}', '\u{200E}', '\u{200F}', '\u{2028}', '\u{2029}', '\u{202A}', '\u{202E}',
        '\u{2060}', '\u{2066}', '\u{2069}', '\u{00AD}', '\u{FEFF}',
    ];
    let mut prefs = Prefs::default();
    for bad in forbidden {
        let path = format!("/roms/gb/Pebble{bad}Quest.gb");
        assert_eq!(fold_rom_key(&path), None, "{bad:?}");
        assert!(!prefs.set_game(&path, LaunchTarget::HomeIcon { core: None }), "{bad:?}");
        let ini = format!("[games]\n{path} = home_icon\n");
        assert_eq!(Prefs::parse(&ini).game_count(), 0, "{bad:?}");
    }
}

#[test]
fn loads_missing_file_as_default_and_saves_atomically_to_card() {
    let base = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"));
    let root = base.join("emu-prefs-io");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let fs = crate::host::HostFs::new(&root).unwrap();

    assert_eq!(PREFS_FILE, "/3ds/kgb/emu.ini");
    assert_eq!(load(&fs).unwrap(), Prefs::default());

    let mut prefs = Prefs { global: GlobalDefault::RomFolder, ..Prefs::default() };
    assert!(prefs.set_system("snes", SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds))));
    assert!(prefs.set_game("/roms/gb/Pebble Quest.gb", LaunchTarget::HomeIcon { core: Some("gambatte".into()) }));
    save(&fs, &prefs).unwrap();
    assert_eq!(load(&fs).unwrap(), prefs);

    // Simulates power loss after renaming old file aside.
    let aside = card::aside_path(PREFS_FILE);
    fs.rename(PREFS_FILE, &aside).unwrap();
    assert_eq!(load(&fs).unwrap(), prefs);

    card::write_whole(&fs, PREFS_FILE, &[0xFF, 0xFE]).unwrap();
    assert_eq!(load(&fs).unwrap_err().kind(), io::ErrorKind::InvalidData);
}
