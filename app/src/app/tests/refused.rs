//! Saves that the card refuses are tried again.

use server::config::WebTheme;
use server::platform::Fs;
use server::storage::VIEWS_FILE;
use server::time::Formats;

use super::*;
use crate::tests::wait_until;

/// The app on `sd`, which refuses `file` until told.
fn refusing(name: &str, file: &str) -> (Bench, Arc<dyn Fs>, String) {
    let sd = card(name);
    let mut bench = Bench::on_card(sd.clone(), &answered(), Fake::new());
    bench.app.should_serve = false;
    // A folder stands where the new file is written.
    let part = format!("{file}.kgb-part");
    sd.mkdirs(&part).unwrap();
    (bench, sd, part)
}

fn settle(bench: &mut Bench) {
    wait_until(|| !bench.app.is_settling(), "never settled");
}

/// How many saves the card refused.
fn refusals(bench: &Bench) -> usize {
    lines(bench).iter().filter(|line| line.contains("SAVE ")).count()
}

fn theme(sd: &Arc<dyn Fs>) -> WebTheme {
    Settings::load(sd.as_ref(), Formats::default()).settings.web_theme
}

#[test]
fn a_setting_the_card_refused_is_saved_with_the_next_change_or_at_the_end() {
    let ends: [fn(&mut Bench); 3] = [
        |bench| bench.app.keep_views("sorted by=name".into()),
        |bench| bench.app.shut_down(),
        |bench| bench.app.flush_settings(),
    ];
    for (n, end) in ends.into_iter().enumerate() {
        let (mut bench, sd, part) = refusing(&format!("refused-setting-{n}"), SETTINGS_FILE);
        let picked = WebTheme::ALL[1];
        assert_ne!(theme(&sd), picked);
        bench.app.update_settings(|settings| settings.web_theme = picked);
        // No later frame or second asks the card again.
        for _ in 0..30 {
            bench.app.tick(true);
            settle(&mut bench);
        }
        assert_eq!((refusals(&bench), theme(&sd) == picked), (1, false), "{n}: {:?}", lines(&bench));
        sd.remove_dir(&part).unwrap();
        end(&mut bench);
        settle(&mut bench);
        assert_eq!((refusals(&bench), theme(&sd)), (1, picked), "{n}");
        // Saved, it waits no more.
        assert!(!bench.app.saver.take_unsaved(&bench.app.state), "{n}");
    }
}

#[test]
fn a_list_order_the_card_refused_is_saved_with_the_next_change_or_at_the_end() {
    let ends: [fn(&mut Bench); 2] = [
        |bench| bench.app.update_settings(|settings| settings.web_theme = WebTheme::ALL[1]),
        |bench| bench.app.flush_settings(),
    ];
    for (n, end) in ends.into_iter().enumerate() {
        let (mut bench, sd, part) = refusing(&format!("refused-views-{n}"), VIEWS_FILE);
        bench.app.keep_views("sorted by=name".into());
        for _ in 0..30 {
            bench.app.tick(true);
            settle(&mut bench);
        }
        assert_eq!(refusals(&bench), 1, "{n}: {:?}", lines(&bench));
        assert_eq!(bench.app.read_views(), "", "{n}");
        sd.remove_dir(&part).unwrap();
        end(&mut bench);
        settle(&mut bench);
        assert_eq!(bench.app.read_views(), "sorted by=name", "{n}");
    }
}
