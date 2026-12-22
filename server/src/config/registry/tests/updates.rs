//! The update settings, drawn on the Updates page.

use super::*;

#[test]
fn only_the_update_settings_name_their_check_s_last_run() {
    let last: Vec<(&str, Check)> =
        UPDATES.iter().filter_map(|page_row| Some((page_row.entry.key, page_row.row.last_run?))).collect();
    let expected = [("app_check", Check::App), ("homebrew_at_start", Check::List), ("games_at_start", Check::Games)];
    assert_eq!(last, expected);
    assert!(PAGE.iter().all(|page_row| page_row.row.last_run.is_none()));
}
