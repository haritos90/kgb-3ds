//! The log level the settings keep and the log wants.

use super::*;

#[test]
fn the_log_screen_follows_the_debug_options_until_its_level_is_chosen() {
    let console = Formats { date: DateFormat::YearMonthDay, time: TimeFormat::TwentyFourHour };
    let debugging = Settings { is_debug: true, ..Settings::defaults(console) };
    assert_eq!((Settings::default().system_log_level(), debugging.system_log_level()), (Level::Normal, Level::Verbose));
    let file = debugging.serialize(console);
    assert!(!file.contains("system_log"), "{file}");
    let mut chosen = debugging;
    entry("system_log").set(&mut chosen, Value::Choice(1));
    assert_eq!(chosen.system_log_level(), Level::Normal);
    let file = chosen.serialize(console);
    assert!(file.contains("system_log=normal\n"), "{file}");
    let read = Settings::parse(&file, console);
    assert_eq!((read, Settings { is_debug: false, ..read }.system_log_level()), (chosen, Level::Normal));
    // A level stays chosen when the debug options go off.
    assert_eq!(Settings::parse("system_log=verbose\n", console).system_log, Some(Level::Verbose));
    assert_eq!(Settings::parse("system_log=loud\n", console), Settings::defaults(console));
    // Older files hold a level that no view uses.
    assert_eq!(Settings::parse("home_log=verbose\ntheme=light\n", console), Settings::parse("theme=light\n", console));
}

#[test]
fn a_level_is_kept_while_the_log_shows_it() {
    let settings = |system_log, debug| Settings { is_debug: debug, system_log, ..Settings::default() };
    let kept = |settings: Settings| Level::ALL.map(|level| settings.wants(level));
    assert_eq!(kept(Settings::default()), [true, true, false]);
    assert_eq!(kept(settings(Some(Level::Key), true)), [true, false, false]);
    assert_eq!(kept(settings(None, true)), [true, true, true]);
    assert_eq!(kept(settings(Some(Level::Verbose), false)), [true, true, true]);
}
