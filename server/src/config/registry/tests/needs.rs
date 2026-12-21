//! The rows that wait for a switch or a console.

use super::*;

#[test]
fn nand_rows_need_the_debug_options_and_nand_access() {
    let (nand, pin) = (entry("nand"), entry("nand_pin"));
    let off = board();
    let debugging = Settings { is_debug: true, ..off };
    let allowed = Settings { is_nand_on: true, ..debugging };
    assert_eq!([nand, pin].map(|entry| entry.is_available(&off)), [false, false]);
    assert_eq!([nand, pin].map(|entry| entry.is_available(&debugging)), [true, false]);
    assert_eq!([nand, pin].map(|entry| entry.is_available(&allowed)), [true, true]);
    assert!(nand.asks_first && !pin.asks_first && !entry("debug").asks_first);
    assert!(entry("web").is_available(&off));
}

/// Every mix of the switches a row can wait for.
fn switch_states() -> impl Iterator<Item = Settings> {
    (0..8).map(|bits| Settings {
        is_pin_enabled: bits & 1 > 0,
        is_debug: bits & 2 > 0,
        is_nand_on: bits & 4 > 0,
        ..board()
    })
}

#[test]
fn a_row_that_can_grey_names_the_switch_it_needs() {
    for page_row in &PAGE {
        let entry = page_row.entry;
        let can_grey = switch_states().any(|settings| !entry.is_available(&settings));
        // The name it shows is the needed row's own label.
        let named = entry.need().filter(|need| need.kind() == Kind::Switch).and_then(|need| need.row);
        assert_eq!(can_grey, named.is_some(), "{} greys without naming a switch row", entry.key);
    }
    let unknown: Vec<&str> =
        ENTRIES.iter().filter(|entry| entry.needs.is_some() && entry.need().is_none()).map(|entry| entry.key).collect();
    assert!(unknown.is_empty(), "needs a setting that does not exist: {unknown:?}");
    let needs: Vec<(&str, &str)> = PAGE.iter().filter_map(|row| Some((row.entry.key, row.entry.need()?.key))).collect();
    let access = [("link_life", "pin"), ("sign_out_all", "pin"), ("apps", "pin"), ("app_password", "apps")];
    assert_eq!(needs, [&access[..], &[("nand", "debug"), ("nand_pin", "nand")]].concat());
    // Right under what it requires, a greyed row names nothing.
    let under: Vec<&str> = PAGE.iter().filter(|row| is_under_its_need(row.entry)).map(|row| row.entry.key).collect();
    assert_eq!(under, ["link_life", "app_password"]);
    let apps = entry("apps");
    assert!(apps.is_available(&board()) && !apps.is_available(&Settings { is_pin_enabled: false, ..board() }));
}

#[test]
fn only_the_screenshot_keys_wait_for_a_new_3ds() {
    let waiting: Vec<&str> = ENTRIES.iter().filter(|entry| !entry.suits(false)).map(|entry| entry.key).collect();
    assert_eq!(waiting, ["screenshot_keys"]);
    assert!(ENTRIES.iter().all(|entry| entry.suits(true)));
    assert_eq!(text("screenshot_keys", &board(), card()), "X + Y");
}
