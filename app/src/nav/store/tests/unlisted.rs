//! The Store while the console has not listed its titles.

use server::games::TitleIds;
use server::games::play_later;
use ui::model::StoreCheck;

use super::games::{ALL, BRASS, DUSK, first_option, games_of, place, select};
use super::*;

const WAITS: &str = "Titles not read yet";

/// Both tables on the card `name`; no title is listed.
fn unlisted(name: &str) -> Bench {
    let bench = Bench::new(name, Some(&unchecked()));
    stock(&bench, &ROWS);
    bench.fake.listing().forget();
    place(&bench);
    opened(bench)
}

fn greyed(name: &str) -> (String, String, bool) {
    (name.into(), WAITS.into(), false)
}

#[test]
fn homebrew_shows_unmarked_until_the_titles_are_listed() {
    let mut bench = unlisted("unlisted-homebrew");
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.counts), (StoreCheck::Current, true, vec![ROWS.len()]));
    view(&mut bench, "Name");
    let rows = names(&mut bench);
    assert_eq!(rows[0], ("Anvil Backup".into(), Standing::Unknown));
    assert!(rows.iter().all(|(_, standing)| *standing == Standing::Unknown), "{rows:?}");
    assert_eq!(first_option(&mut bench), greyed("Install"));
    let known = details(&mut bench);
    assert_eq!(value(&known, "Status"), Some(WAITS));
    option(&mut bench, "Details");
    bench.press(Key::A);
    assert!(bench.nav.ask.is_none(), "Details' own key installs nothing");
    leave(&mut bench);
    for filter in [StoreFilter::Installed, StoreFilter::Updates, StoreFilter::New] {
        show(&mut bench, filter);
        let shown = list(&mut bench);
        assert_eq!((shown.check, shown.rows.total), (StoreCheck::Unlisted, 0), "{filter:?}");
    }
    show(&mut bench, StoreFilter::All);
    bench.read_titles(&[app(ANVIL, "2.3.0"), app(EMBER, "5.0.2")]);
    settle(&mut bench);
    assert_eq!(names(&mut bench)[0], ("Anvil Backup".into(), Standing::Update));
    assert_eq!(list(&mut bench).counts.len(), 5);
    assert_eq!(first_option(&mut bench), ("Update".into(), String::new(), true));
}

#[test]
fn games_show_unmarked_until_the_titles_are_listed() {
    let bench = unlisted("unlisted-games");
    play_later::add(bench.app.sd.as_ref(), BRASS, "Brass Lantern", 1, &TitleIds::default()).unwrap();
    let mut bench = games_of(bench);
    settle(&mut bench);
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.rows.total, shown.counts), (StoreCheck::Current, ALL, vec![ALL]));
    let rows = names(&mut bench);
    assert_eq!(rows[0], ("Amber Hollow".into(), Standing::Unknown));
    assert_eq!(rows[1], ("Brass Lantern".into(), Standing::Listed));
    assert_eq!(first_option(&mut bench), greyed("Add to Play later"));
    for filter in [StoreFilter::Installed, StoreFilter::NotInstalled] {
        show(&mut bench, filter);
        let shown = list(&mut bench);
        assert_eq!((shown.check, shown.rows.total), (StoreCheck::Unlisted, 0), "{filter:?}");
    }
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(names(&mut bench), named(&[("Brass Lantern", Standing::Listed)]));
    option(&mut bench, "Remove from Play later");
    assert_eq!(list(&mut bench).rows.total, 0, "leaving it needs no titles");
    show(&mut bench, StoreFilter::All);
    relist(&bench, &[app(DUSK, "1.0.0")]);
    settle(&mut bench);
    select(&mut bench, "Dusk Ferry");
    assert_eq!(first_option(&mut bench), ("Add to Play later".into(), "Installed".into(), false));
    assert_eq!(list(&mut bench).counts, [ALL, 1, ALL - 1, 0]);
}

#[test]
fn pages_wait_for_the_titles() {
    let mut bench = unlisted("unlisted-pages");
    assert!(bench.app.state.shelf().share().apps.is_none());
    bench.read_titles(&[app(ANVIL, "2.3.0")]);
    settle(&mut bench);
    assert!(bench.app.state.shelf().share().apps.is_some());
}
