//! Launching an installed title.

use server::lock::LockExt;
use server::platform::{Media, Power, Title};
use server::toast::Toast;
use ui::model::{Key, Tab, Touch};

use super::{SOME_GAME, installed, menu, powered};
use crate::nav::tests::{confirm, on, prompt};
use crate::platform::Platform;
use crate::tests::Bench;

/// The question whether to launch the one title, open.
fn asked(name: &str) -> Bench {
    let mut bench = on(name, Tab::Home);
    installed(&bench, &[SOME_GAME]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.press(Key::A);
    assert!(menu(&mut bench)[0].1, "Launch is offered");
    bench.press(Key::A);
    prompt(&mut bench);
    bench
}

/// Why the title did not start, and what was asked.
fn refused(bench: &mut Bench) -> (Option<(Toast, Vec<String>)>, Vec<Power>) {
    confirm(bench);
    let raised = bench.app.refusals.take_toast().map(|raised| (raised.toast, raised.values));
    (raised, powered(bench))
}

#[test]
fn a_title_is_started_only_while_it_is_installed() {
    let mut bench = asked("launch-title");
    assert_eq!(refused(&mut bench), (None, vec![Power::Launch(SOME_GAME, Media::Sd)]));
    let not = |cause: &str| Some((Toast::NotStarted, vec![cause.to_string()]));
    let mut bench = asked("launch-title-gone");
    // Removed from the web page meanwhile.
    bench.fake.listing().forget();
    installed(&bench, &[]);
    assert_eq!(refused(&mut bench), (not("unknown title"), Vec::new()));
    let mut bench = asked("launch-title-unlisted");
    bench.fake.listing().forget();
    assert_eq!(refused(&mut bench), (not("title list still being read"), Vec::new()));
}

#[test]
fn the_game_on_the_card_is_started_while_it_is_in_its_slot() {
    let on_card = |name: &str| {
        let mut bench = on(name, Tab::Home);
        installed(&bench, &[]);
        bench.fake.listing().set_card(Some(Title { id: SOME_GAME, ..Title::default() }));
        bench.tap(Touch::Tab(Tab::Titles));
        bench.press(Key::A);
        bench.press(Key::A);
        prompt(&mut bench);
        bench
    };
    let mut bench = on_card("launch-card");
    assert_eq!(refused(&mut bench), (None, vec![Power::Launch(SOME_GAME, Media::GameCard)]));
    let mut bench = on_card("launch-card-out");
    bench.fake.listing().set_card(None);
    let raised = Some((Toast::NotStarted, vec!["unknown title".to_string()]));
    assert_eq!(refused(&mut bench), (raised, Vec::new()));
}

#[test]
fn a_jump_that_is_refused_says_why() {
    let mut bench = asked("launch-title-refused");
    bench.fake.host.power.locked().push(Power::Off);
    let before = bench.logged();
    let (raised, asked) = refused(&mut bench);
    assert_eq!(raised, Some((Toast::NotStarted, vec!["already closing".to_string()])));
    assert_eq!(asked, [Power::Off]);
    assert_eq!(bench.logged(), before, "nothing says it was launched");
}
