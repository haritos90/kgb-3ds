use server::config::AppUpdates;
use ui::model::{CONFIRM_KEY, Grid, Line, Tab, Tone, Touch};

use super::*;
use crate::tests::{Bench, Fake, NEWER, OWN, launched, package, site, stand_in};

fn offers(kept: Option<Kept>) -> Offers {
    Offers { can_cancel: false, can_cancel_all: false, undo: None, can_install: false, kept }
}

#[test]
fn delete_forever_acts_on_a_kept_download_and_greyed_cells_say_why() {
    let free = offers(Some(Kept { has_link: true, is_busy: false }));
    assert!(free.allows(Choice::Resume) && free.allows(Choice::Forget));
    let resend = offers(Some(Kept { has_link: false, is_busy: false }));
    assert!(!resend.allows(Choice::Resume) && resend.allows(Choice::Forget));
    assert_eq!(resend.held_back(Choice::Resume), Some(Label::JobSendAgain));
    let busy = offers(Some(Kept { has_link: true, is_busy: true }));
    assert!(!busy.allows(Choice::Resume) && !busy.allows(Choice::Forget));
    let why = (busy.held_back(Choice::Resume), busy.held_back(Choice::Forget));
    assert_eq!(why, (Some(Label::JobBusy), Some(Label::JobBusy)));
    assert_eq!(offers(None).held_back(Choice::Resume), None, "other rows say nothing");
}

#[test]
fn cancelling_a_download_says_it_is_deleted_and_y_confirms() {
    let ask = |deletes_part| Ask::CancelJob {
        id: 1,
        name: "app.cia".into(),
        title: Label::PromptCancelInstall,
        deletes_part,
    };
    let prompt = |ask: Ask| ask.prompt(false).unwrap();
    let said = Line::new(language::string(Label::PromptDownloadDeleted), Tone::Bad);
    assert_eq!(prompt(ask(true)).lines, [said]);
    assert!(prompt(ask(false)).lines.is_empty());
    let delete = Ask::DeleteDownload { id: "A1".into(), name: "app.cia".into(), size: 1 };
    assert_eq!(prompt(delete).confirm.map(|own| own.key), Some(CONFIRM_KEY));
}

/// Options as the touch screen shows them.
fn grid(bench: &mut Bench) -> Grid {
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options") };
    grid
}

#[test]
fn install_on_a_downloaded_release_asks_what_the_start_asks() {
    let served = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let mut bench = launched("options-install", AppUpdates::Download, served);
    bench.tick();
    bench.tap(Touch::Tab(Tab::Activity));
    // The start's own question, answered.
    bench.nav.ask = None;
    bench.press(Key::X);
    let at = CHOICES.iter().position(|choice| *choice == Choice::Install).unwrap();
    let cell = grid(&mut bench).cells[at].clone();
    assert!(cell.is_enabled && cell.opens_more, "{cell:?}");
    bench.tap(Touch::Row(at));
    assert!(matches!(bench.nav.ask, Some(Ask::Release(_))), "no question");
    assert!(!bench.app.is_installing_update() && bench.app.state.finished_installs().is_empty());
}
