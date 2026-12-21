//! The log levels the settings keep and the views want.

use super::*;

#[test]
fn the_log_screen_follows_the_debug_options_until_its_level_is_chosen() {
    let console = Formats { date: DateFormat::YearMonthDay, time: TimeFormat::TwentyFourHour };
    let debugging = Settings { is_debug: true, ..Settings::defaults(console) };
    assert_eq!((Settings::default().system_log_level(), debugging.system_log_level()), (Level::Normal, Level::Verbose));
    let file = debugging.serialize(console);
    assert!(!file.contains("system_log") && !file.contains("home_log"), "{file}");
    let mut chosen = debugging;
    entry("system_log").set(&mut chosen, Value::Choice(1));
    entry("home_log").set(&mut chosen, Value::Choice(0));
    assert_eq!((chosen.system_log_level(), chosen.home_log), (Level::Normal, Level::Key));
    let file = chosen.serialize(console);
    assert!(file.contains("system_log=normal\n") && file.contains("home_log=key\n"), "{file}");
    let read = Settings::parse(&file, console);
    assert_eq!((read, Settings { is_debug: false, ..read }.system_log_level()), (chosen, Level::Normal));
    // A level stays chosen when the debug options go off.
    assert_eq!(Settings::parse("system_log=verbose\n", console).system_log, Some(Level::Verbose));
    assert_eq!(Settings::parse("system_log=loud\nhome_log=home\n", console), Settings::defaults(console));
}

#[test]
fn a_level_is_kept_while_a_view_shows_it() {
    let settings =
        |home_log, system_log, debug| Settings { is_debug: debug, home_log, system_log, ..Settings::default() };
    let kept = |settings: Settings| Level::ALL.map(|level| settings.wants(level));
    assert_eq!(kept(Settings::default()), [true, true, false]);
    assert_eq!(kept(settings(Level::Key, Some(Level::Key), true)), [true, false, false]);
    assert_eq!(kept(settings(Level::Key, None, true)), [true, true, true]);
    assert_eq!(kept(settings(Level::Verbose, Some(Level::Key), false)), [true, true, true]);
}
