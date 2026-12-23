//! The icons follow a successful homebrew check.

use server::homebrew::icons::{ICON_SIDE, ICONS_NAME};
use server::storage::ICONS_FILE;
use ui::picture;

use super::*;
use crate::tests::{ICON, icon_site, icons_of};

fn site(names: &[&str]) -> Served {
    icon_site(&paddle("v1.0.0"), names, &table_signer())
}

/// The log's lines about the icons.
fn told(app: &App) -> Vec<String> {
    let locale = ui::Language::DEFAULT.locale();
    let lines: Vec<String> = app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect());
    lines.into_iter().filter(|line| line.contains("icons")).collect()
}

#[test]
fn a_new_table_brings_its_icons_and_the_next_start_has_them() {
    let bench = table_launch("icons-new", site(&["Paddle"]));
    let homebrew = &bench.app.homebrew;
    let (before, stamp) = (homebrew.brought.icons.get(), homebrew.stamp());
    assert!(before.is_empty());
    let (end, asked) = table_checked(&bench.app, &bench.fake);
    let whole = vec![at(HASH_NAME), signature_path(&at(HASH_NAME)), at(TABLE_NAME), at(ICONS_NAME)];
    assert_eq!((end, asked), (JobEnd::Done, whole));
    assert_eq!(*bench.fake.trusted.lock().unwrap(), [Trust::Public; 4], "the certificate must check out");
    let icons = homebrew.brought.icons.get();
    assert!(!Arc::ptr_eq(&before, &icons) && homebrew.stamp() != stamp);
    let png = icons.png(bench.app.sd.as_ref(), "Paddle").unwrap();
    assert_eq!((png.as_slice(), told(&bench.app)), (ICON, Vec::new()));
    let shown = picture::decode(&png, 0).unwrap();
    assert!(shown.is_size((ICON_SIDE as i32, ICON_SIDE as i32)));
    assert_eq!((shown.pixels()[0], shown.pixels()[47]), (0xF800, 0), "red, then the colour behind");
    // The next start reads them; its check asks no more.
    let fake = Arc::new(Fake::installed(OWN, site(&["Paddle"])));
    let next = App::trusting(fake.clone(), bench.app.sd.clone(), trusted());
    let kept = next.homebrew.brought.icons.get();
    assert_eq!((kept.has("Paddle"), kept.has("Relay")), (true, false));
    assert_eq!(table_checked(&next, &fake), (JobEnd::Done, vec![at(HASH_NAME)]));
    assert!(Arc::ptr_eq(&kept, &next.homebrew.brought.icons.get()), "the same icons stay the same");
}

#[test]
fn icons_that_do_not_come_leave_the_check_done_and_are_tried_again() {
    let bench = table_launch("icons-gone", site(&["Paddle"])[..3].to_vec());
    let (end, _) = table_checked(&bench.app, &bench.fake);
    assert_eq!((end, bench.app.homebrew.check_state(Check::List)), (JobEnd::Done, CheckState::Ok));
    assert!(bench.app.homebrew.take_new() && bench.app.homebrew.brought.icons.get().is_empty());
    assert_eq!(told(&bench.app), ["Check homebrew icons: GitHub answered an error (404)"]);
    let mut fake = Fake::installed(OWN, site(&["Paddle"]));
    fake.cut = Some(at(ICONS_NAME));
    assert_eq!(relaunched(&bench, fake), (JobEnd::Done, vec![at(HASH_NAME), at(ICONS_NAME)]));
    assert!(bench.app.sd.stat(ICONS_FILE).is_err());
    let (end, asked) = relaunched(&bench, Fake::installed(OWN, site(&["Paddle"])));
    assert_eq!((end, asked.len()), (JobEnd::Done, 2));
    assert_eq!(bench.app.sd.read_all(ICONS_FILE).unwrap(), icons_of(&["Paddle"]));
}

#[test]
fn a_check_cancelled_among_the_icons_keeps_its_table_and_logs_nothing() {
    let bench = table_launch("icons-cancelled", site(&["Paddle"]));
    let state = bench.app.state.clone();
    *bench.fake.during.lock().unwrap() = Some(Box::new(move |url| {
        if url.ends_with(ICONS_NAME) {
            state.cancel_all();
        }
    }));
    let (end, asked) = table_checked(&bench.app, &bench.fake);
    assert_eq!((end, asked.len()), (JobEnd::Done, 4));
    assert!(bench.app.homebrew.take_new() && bench.app.homebrew.brought.icons.get().is_empty());
    assert_eq!(told(&bench.app), Vec::<String>::new());
}
