use server::config::{Settings, UndoSpace};
use server::platform::{Media, Title, Titles};
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::undo;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Touch};

use crate::language;
use crate::nav::tests::{answer, confirm, fill_card, on, pass_guard, prompt};
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

mod held;

const FOLDER: &str = "/luma/titles/0004000000055D00";
const OTHER_FOLDER: &str = "/luma/titles/0004000000194F00";
const PLAYED: u64 = 0x0004_0000_0012_6300;
const GONE: u64 = 0x0004_0000_0005_5D00;
const BOUGHT: u64 = 0x0004_0000_0019_4F00;
const KEPT_GAME: u64 = 0x0004_0000_0006_6600;
const ACCOUNT: u32 = 0x0123_4567;
/// A shop ticket: RSA-2048 signed, fields after the signature.
const SHOP_SIGNATURE: u32 = 0x0001_0004;
const SIGNATURE_BYTES: usize = 0x140;
const TICKET_BYTES: usize = 0x350;
const INDEX_MARK: u32 = 0x0001_0014;

/// A whole shop ticket for `title`, bought by `account`.
fn ticket(title: u64, id: u64, account: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; TICKET_BYTES];
    bytes[..4].copy_from_slice(&SHOP_SIGNATURE.to_be_bytes());
    let index_bytes = (TICKET_BYTES - SIGNATURE_BYTES - 0x164) as u32;
    let fields: [(usize, &[u8]); 7] = [
        (0, b"Root-CA00000003-XS0000000c"),
        (0x90, &id.to_be_bytes()),
        (0x9C, &title.to_be_bytes()),
        (0xDC, &account.to_be_bytes()),
        (0x164, &INDEX_MARK.to_be_bytes()),
        (0x168, &index_bytes.to_be_bytes()),
        (0x170, &INDEX_MARK.to_be_bytes()),
    ];
    for (at, field) in fields {
        bytes[SIGNATURE_BYTES + at..SIGNATURE_BYTES + at + field.len()].copy_from_slice(field);
    }
    bytes
}

fn text(label: Label) -> String {
    language::string(label)
}
/// Menu rows: Updates, Settings, Log, Notes, Pending, then sweeps.
const TICKETS_ROW: usize = 5;
const MODS_ROW: usize = 6;
/// Delete forever, in a job's Options.
const FORGET_CELL: usize = 3;

/// Steps down to `row` on System's menu and opens it.
fn open(bench: &mut Bench, row: usize) {
    for _ in 0..row {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
}

/// The open sweep page's note.
fn note(bench: &mut Bench) -> String {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    menu.note
}

/// Fills the space with `count` ticket copies, as one entry.
fn fill(bench: &Bench, count: usize) {
    let (card, state) = (bench.app.sd.as_ref(), &bench.app.state);
    let items = (0..count).map(|_| undo::Item::ticket(BOUGHT, 4)).collect();
    let mut keeping = undo::Keeping::plan(card, state, undo::limit_now(state), items).unwrap().unwrap();
    (0..count).for_each(|at| keeping.write(at, b"tick").unwrap());
    keeping.close(None).unwrap();
}

/// The names the open sweep page lists.
fn names(bench: &mut Bench) -> Vec<String> {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    menu.rows.rows.into_iter().map(|row| row.name).collect()
}

#[test]
fn unused_mods_are_listed_asked_about_and_removed() {
    let mut bench = on("sweep-mods", Tab::System);
    let sd = bench.app.sd.clone();
    [FOLDER, "/luma/titles/notes"].into_iter().for_each(|folder| sd.mkdirs(folder).unwrap());
    sd.write_all(&format!("{FOLDER}/code.ips"), b"patch").unwrap();
    sd.write_all("/luma/titles/notes/read.txt", b"mine").unwrap();
    open(&mut bench, MODS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench), ["0004000000055D00"]);
    bench.press(Key::A);
    assert_eq!(prompt(&mut bench).title, language::string(Label::PromptUnusedMods));
    confirm(&mut bench);
    bench.screens();
    assert!(bench.app.sd.stat(FOLDER).is_err());
    assert!(bench.app.sd.stat("/luma/titles/notes/read.txt").is_ok());
    assert_eq!(names(&mut bench), [language::string(Label::EmptyNoUnusedMods)]);
    bench.press(Key::B);
    assert!(bench.nav.system.is_at_menu());
}

#[test]
fn with_the_undo_space_off_the_mods_question_promises_no_undo() {
    let off = Settings { undo_space: UndoSpace::OFF, ..answered() };
    let mut bench = Bench::new("sweep-mods-off", Some(&off));
    bench.tap(Touch::Tab(Tab::System));
    bench.app.sd.mkdirs(FOLDER).unwrap();
    open(&mut bench, MODS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench), ["0004000000055D00"]);
    bench.press(Key::A);
    let lines: Vec<String> = prompt(&mut bench).lines.into_iter().map(|line| line.text).collect();
    let said = |label: Label| lines.contains(&language::counted(label, 1));
    assert!(said(Label::PromptModsForever) && !said(Label::PromptModsUndo));
}

#[test]
fn on_a_full_card_the_mods_question_promises_no_undo() {
    let mut bench = on("sweep-mods-full", Tab::System);
    bench.app.sd.mkdirs(FOLDER).unwrap();
    open(&mut bench, MODS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench), ["0004000000055D00"]);
    fill_card(&mut bench);
    bench.press(Key::A);
    let lines: Vec<String> = prompt(&mut bench).lines.into_iter().map(|line| line.text).collect();
    assert!(lines.contains(&language::counted(Label::PromptModsForever, 1)), "{lines:?}");
}

#[test]
fn mods_of_a_game_installed_while_the_page_is_open_leave_the_list() {
    let mut bench = on("sweep-mods-installed", Tab::System);
    bench.app.sd.mkdirs(FOLDER).unwrap();
    open(&mut bench, MODS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench), ["0004000000055D00"]);
    let install = Job::new(Kind::Install, Subject::Path("/game.cia".into()));
    let install = bench.app.state.begin(install, 0, Reach::Anywhere);
    bench.screens();
    bench.fake.host.add_title(Title { id: GONE, media: Some(Media::Sd), ..Title::default() });
    install.end(JobEnd::Done);
    bench.screens();
    assert_eq!(names(&mut bench), [text(Label::EmptyNoUnusedMods)]);
    bench.press(Key::A);
    assert!(bench.nav.ask.is_none());
}

#[test]
fn a_game_installed_under_the_mods_question_keeps_its_folder() {
    let mut bench = on("sweep-mods-asked", Tab::System);
    [FOLDER, OTHER_FOLDER].into_iter().for_each(|folder| bench.app.sd.mkdirs(folder).unwrap());
    open(&mut bench, MODS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench).len(), 2);
    bench.press(Key::A);
    prompt(&mut bench);
    bench.fake.host.add_title(Title { id: GONE, media: Some(Media::Sd), ..Title::default() });
    confirm(&mut bench);
    bench.screens();
    let is_there = |folder: &str| bench.app.sd.stat(folder).is_ok();
    assert_eq!((is_there(FOLDER), is_there(OTHER_FOLDER)), (true, false));
    assert_eq!(bench.toast().as_deref(), Some("Kept 1 folder: now in use"));
}

#[test]
fn an_sd_card_listing_no_titles_says_why_and_offers_nothing() {
    let mut bench = on("sweep-no-titles", Tab::System);
    bench.fake.host.add_ticket(ticket(GONE, 4, 0));
    open(&mut bench, TICKETS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench), [text(Label::EmptyNoSdTitles)]);
    bench.press(Key::A);
    assert!(bench.nav.ask.is_none());
}

#[test]
fn unused_tickets_are_listed_purchases_asked_apart_and_x_keeps_them() {
    let mut bench = on("sweep-tickets", Tab::System);
    let host = &bench.fake.host;
    host.add_title(Title { id: PLAYED, media: Some(Media::Sd), ..Title::default() });
    [ticket(PLAYED, 1, 0), ticket(GONE, 4, 0), ticket(BOUGHT, 6, ACCOUNT)]
        .into_iter()
        .for_each(|it| host.add_ticket(it));
    open(&mut bench, TICKETS_ROW);
    bench.screens();
    let (others, purchases) = (text(Label::GroupOtherTickets), text(Label::GroupPurchases));
    assert_eq!(names(&mut bench), [others.as_str(), "0004000000055D00", &purchases, "0004000000194F00"]);
    bench.press(Key::A);
    let first = prompt(&mut bench);
    assert_eq!(first.title, text(Label::PromptUnusedTickets));
    assert!(first.lines.iter().any(|line| line.text == text(Label::PromptTicketsElsewhere)));
    confirm(&mut bench);
    let second = prompt(&mut bench);
    assert_eq!(
        (second.title, second.lines[0].text.clone()),
        (text(Label::PromptRemovePurchases), text(Label::PromptPurchasesNeeded))
    );
    answer(&mut bench, Key::X);
    bench.screens();
    let host = &bench.fake.host;
    assert_eq!((host.ticket_ids(GONE).unwrap(), host.ticket_ids(BOUGHT).unwrap()), (vec![], vec![6]));
    assert_eq!(names(&mut bench), [purchases.as_str(), "0004000000194F00"]);
}

/// Every line logged so far.
fn logged(bench: &Bench) -> Vec<String> {
    let locale = ui::Language::DEFAULT.locale();
    bench.app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect())
}

#[test]
fn with_debug_options_on_opening_unused_tickets_logs_how_they_read() {
    for is_debug in [false, true] {
        let mut bench = Bench::new("sweep-look", Some(&Settings { is_debug, ..answered() }));
        bench.fake.host.add_title(Title { id: PLAYED, media: Some(Media::Sd), ..Title::default() });
        bench.fake.host.add_ticket(ticket(PLAYED, 1, 0));
        bench.tap(Touch::Tab(Tab::System));
        open(&mut bench, TICKETS_ROW);
        bench.screens();
        let is_look = |line: &String| line.starts_with("STAT ticket") || line.starts_with("STAT pending");
        let looked: Vec<String> = logged(&bench).into_iter().filter(is_look).collect();
        let wanted = ["STAT ticket 0004000000126300", "STAT pending installs: SD -, NAND -"];
        let is_logged = looked.len() == 2 && looked.iter().zip(wanted).all(|(line, start)| line.starts_with(start));
        assert_eq!(is_logged, is_debug, "{looked:?}");
    }
}

#[test]
fn a_sweeps_undo_entry_is_deleted_forever_only_after_the_tickets_warning() {
    let mut bench = on("sweep-forget", Tab::System);
    let host = &bench.fake.host;
    host.add_title(Title { id: PLAYED, media: Some(Media::Sd), ..Title::default() });
    host.add_ticket(ticket(GONE, 4, 0));
    open(&mut bench, TICKETS_ROW);
    bench.screens();
    assert_eq!(names(&mut bench), [text(Label::GroupOtherTickets).as_str(), "0004000000055D00"]);
    bench.press(Key::A);
    confirm(&mut bench);
    bench.screens();
    assert!(bench.fake.host.ticket_ids(GONE).unwrap().is_empty());
    bench.tap(Touch::Tab(Tab::Home));
    bench.press(Key::Down);
    bench.press(Key::A);
    pass_guard(&mut bench);
    bench.tap(Touch::Row(FORGET_CELL));
    let asked = prompt(&mut bench);
    assert!(asked.lines.iter().any(|line| line.text == language::counted(Label::PromptTicketsLost, 1)));
    confirm(&mut bench);
    assert!(undo::entries(bench.app.sd.as_ref(), &bench.app.state).unwrap().is_empty());
}

#[test]
fn past_the_copies_room_the_page_and_question_say_how_many_wait() {
    let mut bench = on("sweep-room", Tab::System);
    let host = &bench.fake.host;
    host.add_title(Title { id: PLAYED, media: Some(Media::Sd), ..Title::default() });
    [ticket(GONE, 4, 0), ticket(KEPT_GAME, 8, 0), ticket(KEPT_GAME, 9, 0)]
        .into_iter()
        .for_each(|it| host.add_ticket(it));
    fill(&bench, undo::TICKETS_MAX - 2);
    open(&mut bench, TICKETS_ROW);
    bench.screens();
    assert_eq!(note(&mut bench), "1 of 3 tickets");
    bench.press(Key::A);
    let asked = prompt(&mut bench);
    assert_eq!(
        (asked.name.as_str(), asked.hint.as_str()),
        ("1 of 3 tickets", "Then 2 more, after Undo or Delete forever")
    );
    confirm(&mut bench);
    bench.screens();
    assert_eq!(bench.toast().as_deref(), Some("Kept 2 tickets: no room for more copies"));
    bench.screens();
    assert_eq!(note(&mut bench), "0 of 2 tickets");
    assert!(bench.fake.host.ticket_ids(GONE).unwrap().is_empty());
    bench.press(Key::A);
    assert_eq!(bench.toast().as_deref(), Some("Not started: the undo space holds 2,000 ticket copies"));
    assert!(bench.screens().1.prompt.is_none());
}
