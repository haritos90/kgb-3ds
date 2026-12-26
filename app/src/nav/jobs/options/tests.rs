use std::time::Duration;

use server::config::AppUpdates;
use server::state::{Active, FinishedInstall, Job, Leave, Reach, Subject, Unfinished, Versions};
use ui::model::{CONFIRM_KEY, Grid, Line, Tab, Tone, Touch};
use ui::screens::Point;

use super::*;
use crate::buttons::Buttons;
use crate::nav::confirm::tests::drawn;
use crate::nav::tests::presses::Hands;
use crate::nav::tests::{answer, on, pass_guard};
use crate::tests::{Bench, Fake, NEWER, OWN, launched, package, site, stand_in};

fn offers(kept: Option<Kept>) -> Offers {
    Offers { can_cancel: false, can_cancel_all: false, can_plan: false, undo: None, can_install: false, kept }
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

fn running(bench: &Bench, kind: JobKind, name: &str) -> Active {
    bench.app.state.begin(Job::new(kind, Subject::Name(name.into())), 9, Reach::Anywhere)
}

#[test]
fn a_press_or_tap_made_twice_opens_the_options_and_cancels_nothing() {
    for kind in [JobKind::Upload, JobKind::Move] {
        let mut bench = on("options-twice", Tab::Home);
        let job = running(&bench, kind, "game.cia");
        bench.press(Key::A);
        bench.press(Key::A);
        assert!(bench.nav.home.has_options() && !job.transfer.is_cancelled(), "{kind:?}: A twice");
        bench.screens();
        bench.tap(row(Choice::Cancel));
        assert!(bench.nav.home.has_options() && !job.transfer.is_cancelled(), "{kind:?}: a tap at once");
        // The pad moves, and B closes, without a wait.
        bench.press(Key::Down);
        assert_eq!(grid(&mut bench).cursor, COLUMNS);
        bench.press(Key::Up);
        bench.press(Key::B);
        assert!(!bench.nav.home.has_options());
        bench.press(Key::A);
        answer(&mut bench, Key::A);
        assert!(job.transfer.is_cancelled(), "{kind:?}: A after a moment");
    }
}

#[test]
fn a_page_opens_the_options_and_the_consoles_press_beside_it_chooses_nothing() {
    let mut bench = on("options-page", Tab::Home);
    let job = running(&bench, JobKind::Upload, "game.cia");
    bench.screens();
    let (bit, none) = (Buttons::from(Key::A), Buttons::empty());
    bench.keys(&Keys::new(bit, bit, bit, (none, 0), None).by(Source::Page));
    assert!(bench.nav.home.has_options());
    bench.press(Key::A);
    assert!(!job.transfer.is_cancelled());
}

#[test]
fn a_finger_twice_on_one_place_of_the_open_row_cancels_nothing() {
    for (x, y) in [(12, 45), (100, 50), (150, 53), (200, 60)] {
        let (mut bench, mut hands) = (on("options-fingers", Tab::Home), Hands::default());
        let job = running(&bench, JobKind::Upload, "game.cia");
        hands.touch(&mut bench, None);
        for _ in 0..2 {
            hands.touch(&mut bench, Some(Point { x, y }));
            hands.touch(&mut bench, None);
            // A frame passes before the finger is down again.
            hands.touch(&mut bench, None);
        }
        assert!(bench.nav.home.has_options() && !job.transfer.is_cancelled(), "at {x}, {y}");
    }
}

#[test]
fn options_close_as_their_transfer_ends_beside_another_of_its_name() {
    let mut bench = on("options-namesake", Tab::Home);
    let (first, second) = (running(&bench, JobKind::Upload, "game.cia"), running(&bench, JobKind::Upload, "game.cia"));
    on_first(&mut bench);
    first.end(JobEnd::Done);
    bench.screens();
    assert!(!bench.nav.home.has_options());
    on_first(&mut bench);
    second.end(JobEnd::Done);
    pass_guard(&mut bench);
    bench.press(Key::A);
    assert!(bench.app.state.transfer_count() == 0 && bench.nav.ask.is_none());
}

#[test]
fn when_done_says_what_is_planned_while_a_job_can_be_followed() {
    let mut bench = on("options-plan", Tab::Home);
    let job = running(&bench, JobKind::Copy, "a");
    on_first(&mut bench);
    let shown = |bench: &mut Bench| {
        let at = CHOICES.iter().position(|choice| *choice == Choice::WhenDone).unwrap();
        grid(bench).cells[at].value.clone()
    };
    assert_eq!(shown(&mut bench), language::string(Label::WhenDoneNothing));
    bench.nav.plan.set(Some(Leave::PowerOff));
    assert_eq!(shown(&mut bench), language::string(Label::WhenDonePowerOff));
    drop(job);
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
    // The start's own question, answered.
    bench.nav.ask = None;
    bench.tap(Touch::Tab(Tab::Home));
    bench.press(Key::Down);
    bench.press(Key::A);
    let at = CHOICES.iter().position(|choice| *choice == Choice::Install).unwrap();
    let cell = grid(&mut bench).cells[at].clone();
    assert!(cell.is_enabled && cell.opens_more, "{cell:?}");
    pass_guard(&mut bench);
    bench.tap(Touch::Row(at));
    assert!(matches!(bench.nav.ask, Some(Ask::Release(_))), "no question");
    assert!(!bench.app.is_installing_update() && bench.app.state.finished_installs().is_empty());
}

/// A kept download, resumed from its kept link.
fn kept(id: &str) -> Unfinished {
    let link = format!("http://192.168.1.20/{id}.cia");
    Unfinished { id: id.into(), full: Some(link.clone()), link, name: format!("{id}.cia"), held: 1, total: 2, size: 2 }
}

/// The Options open on the list's first job.
fn on_first(bench: &mut Bench) {
    if bench.app.state.transfer_count() == 0 {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    assert!(bench.nav.home.has_options());
}

fn row(choice: Choice) -> Touch {
    Touch::Row(CHOICES.iter().position(|own| *own == choice).unwrap())
}

#[test]
fn options_close_with_their_download_and_act_on_no_other() {
    let mut bench = on("options-gone", Tab::Home);
    ["B2", "A1"].into_iter().for_each(|id| bench.app.state.list_unfinished(kept(id)));
    on_first(&mut bench);
    bench.app.state.take_unfinished("A1").unwrap();
    bench.tap(row(Choice::Forget));
    assert!(bench.nav.ask.is_none(), "nothing is asked about its neighbour");
    assert!(!bench.nav.home.has_options());
}

#[test]
fn options_stay_on_a_job_that_ends_under_them() {
    let mut bench = on("options-ended", Tab::Home);
    bench.app.state.list_unfinished(kept("A1"));
    let copy = bench.app.state.begin(Job::new(JobKind::Copy, Subject::Name("a".into())), 1, Reach::Anywhere);
    on_first(&mut bench);
    copy.transfer.set_undo(7);
    copy.end(JobEnd::Done);
    bench.screens();
    assert!(bench.nav.home.has_options());
}

const FILE: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).cia";

#[test]
fn cancelling_an_install_names_how_its_file_ends() {
    let mut bench = on("options-cancel-long", Tab::Home);
    let install = bench.app.state.begin_install(None, FILE, 9, Versions::default());
    on_first(&mut bench);
    pass_guard(&mut bench);
    bench.tap(row(Choice::Cancel));
    let asked = drawn(&mut bench, "Harbor").pop().unwrap();
    assert!(matches!(bench.nav.ask, Some(Ask::CancelJob { .. })) && asked.ends_with("12).cia"), "{asked}");
    drop(install);
}

#[test]
fn the_options_name_a_file_by_how_it_ends_and_a_title_as_before() {
    let named = |test: &str, list: &dyn Fn(&mut Bench) -> Option<Active>| {
        let mut bench = on(test, Tab::Home);
        let running = list(&mut bench);
        on_first(&mut bench);
        let named = drawn(&mut bench, "Harbor").pop().unwrap();
        drop(running);
        named
    };
    let running = named("options-long-running", &|bench| {
        Some(bench.app.state.begin(Job::new(JobKind::Copy, Subject::Path(format!("/cias/{FILE}"))), 1, Reach::Anywhere))
    });
    let installed = named("options-long-installed", &|bench| {
        bench.app.state.finish_install(FinishedInstall::new(FILE, 4096, Duration::from_secs(2), None));
        // A done row has Options while another job runs.
        let other = bench.app.state.begin(Job::new(JobKind::Copy, Subject::Items(2)), 1, Reach::Anywhere);
        bench.press(Key::Down);
        Some(other)
    });
    let download = named("options-long-kept", &|bench| {
        bench.app.state.list_unfinished(Unfinished { name: FILE.into(), ..kept("A1") });
        None
    });
    let texts = [running, installed, download];
    assert!(texts.iter().all(|text| text.ends_with("12).cia")), "{texts:?}");
    let title = Subject::Title("Harbor Lights: The Keeper of the Northern Road".into());
    let title = named("options-long-title", &|bench| {
        Some(bench.app.state.begin(Job::new(JobKind::Uninstall, title.clone()), 1, Reach::Anywhere))
    });
    assert!(title.ends_with('…'), "{title}");
}
