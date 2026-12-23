//! Packages that update a game or add to it.

use super::*;

#[test]
fn an_update_or_dlc_of_a_game_asks_before_it_installs() {
    let game = |media| Title { id: TITLE, media: Some(media), name: "Lantern Bay".into(), ..Title::default() };
    for part in [title_id::UPDATE, title_id::DLC].map(|high| title_id::with_high(TITLE, high)) {
        for (origin, media) in
            [(Origin::Table, Some(Media::Sd)), (store("1"), Some(Media::GameCard)), (store("1"), None)]
        {
            let rig = rig(&format!("game-part-{part:x}"));
            media.map(game).into_iter().for_each(|game| rig.system.add_title(game));
            rig.serve("/a.cia", &test_cia(part));
            let ask = Ask::Game(Changed { game: TITLE, name: media.map(|_| "Lantern Bay".into()) });
            let (before, noted) = (rig.titles(), rig.store.noted().unwrap());
            let start = || rig.start(Order { origin: origin.clone(), ..order("Nice", "a", &PACKAGE) });
            let follow = start();
            assert_eq!(answer(&follow, false), ask, "{origin:?}");
            assert_eq!((rig.end(&follow), rig.titles()), (Err(Fault::cancelled()), before));
            assert_eq!((rig.store.noted().unwrap(), rig.card(), rig.aside().len()), (noted, vec![], 0));
            let follow = start();
            assert_eq!(answer(&follow, true), ask, "{origin:?}");
            assert_eq!((rig.end(&follow), told(&rig, &origin, "Nice").titles), (Ok(()), vec![part]));
            // From now on it is the app's own.
            assert_eq!(rig.end(&start()), Ok(()));
        }
    }
}

#[test]
fn a_question_about_a_game_ends_with_its_run_or_the_app() {
    for (test, is_closing) in [("cancelled", false), ("closing", true)] {
        let rig = rig(&format!("game-{test}"));
        rig.serve("/a.cia", &test_cia(title_id::with_high(TITLE, title_id::UPDATE)));
        let before = rig.titles();
        let follow = rig.start(nice(&PACKAGE));
        assert!(matches!(question(&follow).ask.as_ref(), Ask::Game(_)), "{test}");
        if is_closing {
            assert!(rig.state.begin_closing());
        } else {
            follow.cancel();
        }
        assert_eq!((rig.end(&follow), rig.titles()), (Err(Fault::cancelled()), before), "{test}");
        assert_eq!((rig.card(), rig.aside().len()), (vec![], 0), "{test}");
    }
}

/// `PACKAGE` with the site's second package.
fn second_package() -> [Line<'static>; 3] {
    PACKAGE.map(|(kind, fields)| match (kind, fields) {
        ("downloadFile", _) => (kind, &["file", "https://example.com/b.cia", "output", "/a.cia"][..]),
        line => line,
    })
}

#[test]
fn an_update_of_the_apps_own_title_asks_nothing() {
    let update = title_id::with_high(TITLE, title_id::UPDATE);
    let more = second_package();
    let both = [PACKAGE, more].concat();
    for (test, first, then, ids) in [
        ("listed", None, &more[..], vec![TITLE >> 8 & 0xF_FFFF]),
        ("installed", Some(&PACKAGE[..]), &more[..], vec![]),
        ("in-one-run", None, &both[..], vec![]),
    ] {
        let rig = rig(&format!("own-part-{test}"));
        rig.serve("/a.cia", &test_cia(TITLE));
        rig.serve("/b.cia", &test_cia(update));
        first.into_iter().for_each(|steps| good(&rig, &Origin::Table, steps));
        assert_eq!(rig.end(&rig.start(Order { ids, ..order("Good", "a", then) })), Ok(()), "{test}");
        assert!(rig.titles().contains(&update), "{test}");
    }
}

#[test]
fn an_update_of_the_game_card_asks_though_the_app_brought_its_title() {
    let rig = rig("game-card-part");
    rig.system.add_title(Title { id: TITLE, media: Some(Media::GameCard), ..Title::default() });
    rig.serve("/a.cia", &test_cia(TITLE));
    let update = title_id::with_high(TITLE, title_id::UPDATE);
    rig.serve("/b.cia", &test_cia(update));
    let follow = rig.start(Order { origin: store("1"), ..order("Nice", "a", &[PACKAGE, second_package()].concat()) });
    assert!(matches!(answer(&follow, false), Ask::Game(Changed { game: TITLE, .. })));
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
    assert!(!rig.titles().contains(&update));
}
