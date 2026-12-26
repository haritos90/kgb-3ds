//! Installs, updates and removals from the Store, on made-up sites.

mod add_ons;
mod broken;
mod by_hand;
pub(super) mod deeds;
mod every;
mod guarded;
mod pages;
mod progress;
mod questions;
mod recorded;
mod removals;
mod running;
mod shared;
mod shots;
mod tasks;
mod unplaced;
mod waiting;

use std::fmt::Write as _;
use std::sync::Arc;

use server::archive::pack::Zip;
use server::bytes::hex;
use server::config::UndoSpace;
use server::homebrew::fetch::DATA_BASE;
use server::host::Site;
use server::platform::Fs;
use server::store::follow::Follow;
use sha2::{Digest, Sha256};
use ui::model::{BottomScreen, Line, Prompt, Tone};

use super::super::homebrew::{Running, wanted};
use super::super::sheet::{Kind, Run};
use super::*;
use crate::buttons::Buttons;
use crate::nav::tests::{answer, pass_guard};
use crate::nav::{Ask, Keys};
use crate::remote::Source;
use crate::tests::{Fake, OWN, Served, package, root, wait_some, wait_until, write_note};

const WEB: &str = "https://example.com";
/// Where the stand-in package keeps its title ID.
const TITLE_ID_AT: usize = 0x21CC;
pub(super) const LANTERN: &str = "/3ds/lantern/lantern.3dsx";

/// One app of the made-up store.
pub(super) struct Made {
    name: &'static str,
    version: &'static str,
    ids: &'static str,
    files: &'static str,
    details: String,
}

/// A step's line, its fields and values in turn.
fn step(kind: &str, fields: &[&str]) -> String {
    format!("step\t{kind}\t{}\n", fields.join("\t"))
}

fn download(from: &str, to: &str) -> String {
    step("downloadFile", &["file", &format!("{WEB}/{from}"), "output", to])
}

fn script(name: &str, steps: &[String]) -> String {
    format!("script\t{name}\n{}", steps.concat())
}

/// An app whose first script downloads one file.
pub(super) fn lantern(more: &str) -> Made {
    let file = script("lantern.3dsx", &[download("lantern.3dsx", LANTERN)]);
    let details = format!("before\tKeep a copy of your saves.\n{file}{more}");
    Made { name: "Lantern Sync", version: "1.2", ids: "", files: LANTERN, details }
}

pub(super) fn anvil() -> Made {
    let steps = [
        download("anvil.cia", "/anvil.cia"),
        step("installCia", &["file", "/anvil.cia"]),
        step("deleteFile", &["file", "/anvil.cia"]),
    ];
    Made { name: "Anvil Backup", version: "v2.4.1", ids: "F7A01", files: "", details: script("Anvil.cia", &steps) }
}

/// The CRC-32 a ZIP keeps of a member.
fn crc(bytes: &[u8]) -> u32 {
    let step = |crc: u32, _| if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
    !bytes.iter().fold(u32::MAX, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), step))
}

/// A ZIP that holds one file.
pub(super) fn zip(name: &str, bytes: &[u8]) -> Vec<u8> {
    zip_of(&[(name, bytes)])
}

fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut zip, mut packed) = (Zip::new(0), Vec::new());
    for (name, bytes) in members {
        let head = zip.begin(name);
        let end = zip.end(crc(bytes), bytes.len() as u64);
        packed.extend([head, bytes.to_vec(), end].concat());
    }
    packed.extend(zip.finish());
    packed
}

/// The Store over `apps`, whose links answer `bodies`.
pub(super) fn placed(test: &str, apps: &[Made], bodies: &[(&str, &[u8])]) -> Bench {
    placed_on(test, apps, bodies, &unchecked())
}

/// The table of `apps`, and the site with their details.
fn site_of(apps: &[Made]) -> (String, Served) {
    let (mut table, mut site) = (format!("{HEADER}\n"), Served::new());
    for Made { name, version, ids, files, details } in apps {
        let file = hex(&Sha256::digest(details.as_bytes()))[..32].to_string();
        writeln!(table, "{name}\t{version}\t2099-01-01\t{ids}\t{files}\tPat Reed\tapp\tmit\t4\tA test.\t{file}\t")
            .unwrap();
        // One app's details never made it to the site.
        if *name != "Lost Lantern" {
            site.push((format!("{DATA_BASE}/apps/{file}.tsv"), details.as_bytes().to_vec()));
        }
    }
    (table, site)
}

fn placed_on(test: &str, apps: &[Made], bodies: &[(&str, &[u8])], settings: &Settings) -> Bench {
    placed_over(crate::tests::card(test), apps, bodies, settings)
}

/// The same on `sd`.
pub(super) fn placed_over(sd: Arc<dyn Fs>, apps: &[Made], bodies: &[(&str, &[u8])], settings: &Settings) -> Bench {
    let (table, mut site) = site_of(apps);
    site.extend(bodies.iter().map(|(name, body)| (format!("{WEB}/{name}"), body.to_vec())));
    let bench = Bench::on_card(sd, settings, Fake::installed(OWN, site));
    for (name, body) in bodies {
        let answer = Site::Body { bytes: body.to_vec(), length: Some(body.len() as u64) };
        bench.fake.host.sites.serve(&format!("{WEB}/{name}"), answer);
    }
    bench.app.sd.write_all(RELEASES_FILE, table.as_bytes()).unwrap();
    bench.read_titles(&[]);
    opened(bench)
}

/// A table with a newer version of every app.
pub(super) fn publish(bench: &mut Bench) {
    let table = String::from_utf8(bench.app.sd.read_all(RELEASES_FILE).unwrap()).unwrap();
    let newer = [("2099-02-01", "2099-03-01"), ("2099-01-01", "2099-02-01")];
    let newer = newer.iter().fold(table, |table, (old, new)| table.replace(&format!("\t{old}"), &format!(".1\t{new}")));
    bench.app.sd.write_all(RELEASES_FILE, newer.as_bytes()).unwrap();
    bench.nav.titles.reload_homebrew();
    settle(bench);
}

pub(super) fn prompt(bench: &mut Bench) -> Prompt {
    bench.screens_at_rest();
    asked(bench).expect("a sheet")
}

pub(super) fn asked(bench: &mut Bench) -> Option<Prompt> {
    let BottomScreen { prompt, .. } = bench.screens().1;
    prompt.map(|prompt| (*prompt).clone())
}

/// The sheet's lines as text.
pub(super) fn lines(prompt: &Prompt) -> Vec<&str> {
    prompt.lines.iter().map(|line| line.text.as_str()).collect()
}

/// Every fact above the sheet, scrolled through.
fn every_fact(bench: &mut Bench) -> Vec<(String, String)> {
    let mut found = page(bench);
    loop {
        let seen = found.len();
        bench.press(Key::Right);
        let more = page(bench);
        // A page may repeat rows of the last one.
        let known = (0..=more.len()).rev().find(|count| found.ends_with(&more[..*count])).unwrap_or(0);
        found.extend(more.into_iter().skip(known));
        if found.len() == seen {
            return found;
        }
    }
}

/// Every fact in view above the sheet.
pub(super) fn page(bench: &mut Bench) -> Vec<(String, String)> {
    let Top::Properties(page) = bench.screens().0.body else { panic!("no facts above the sheet") };
    paired(page.rows.rows)
}

/// Confirms the sheet; every run it queues, in order.
fn confirm_all(bench: &mut Bench) -> Vec<Arc<Follow>> {
    let installer = bench.app.installer().unwrap();
    // Held: queueing another run drops those that ended.
    let _held = wait_some(|| installer.hold(), "a free queue");
    answer(bench, Key::Y);
    bench.app.store_runs()
}

/// Waits for every job's end; the lists follow.
pub(super) fn finish(bench: &mut Bench) {
    wait_until(|| bench.app.state.transfer_count() == 0 && !bench.app.state.is_installing(), "the queue's end");
    wait_until(|| bench.app.store_runs().iter().all(|run| run.is_ended()), "the run's end");
    settle(bench);
    settle(bench);
}

/// Waits for a run's question on screen.
pub(super) fn question(bench: &mut Bench) -> Prompt {
    wait_some(|| asked(bench), "no question came")
}

pub(super) fn on_card(bench: &Bench, path: &str) -> Option<Vec<u8>> {
    bench.app.sd.read_all(path).ok()
}

fn standing(bench: &mut Bench) -> Standing {
    names(bench)[0].1
}

/// Moves the cursor to the app `name`.
fn move_to(bench: &mut Bench, name: &str) {
    let to = names(bench).iter().position(|(own, _)| own == name).expect(name);
    let at = list(bench).rows.cursor.expect("a cursor");
    let key = if at < to { Key::Down } else { Key::Up };
    for _ in 0..at.abs_diff(to) {
        bench.press(key);
    }
}

/// Runs the chosen app's `label` from Options and confirms it.
pub(super) fn run(bench: &mut Bench, label: &str) {
    option(bench, label);
    let sheet = prompt(bench);
    assert!(sheet.confirm.is_some(), "{sheet:?}");
    answer(bench, Key::Y);
}

#[test]
fn an_app_installs_and_reads_as_installed_without_leaving_the_tab() {
    let mut bench = placed("store-installs", &[lantern("")], &[("lantern.3dsx", b"new")]);
    assert_eq!(standing(&mut bench), Standing::Absent);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Install?", "Lantern Sync 1.2.0"));
    assert_eq!(lines(&sheet), ["Writes lantern.3dsx", "Downloads from example.com"]);
    let facts = page(&mut bench);
    assert_eq!(value(&facts, "Writes"), Some(LANTERN));
    assert_eq!(value(&facts, "Note"), Some("Keep a copy of your saves."));
    answer(&mut bench, Key::Y);
    assert_eq!(asked(&mut bench), None);
    finish(&mut bench);
    let run = &bench.app.store_runs()[0];
    assert_eq!(run.look().phase, server::store::follow::Phase::Ended(Ok(())));
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"new"[..]));
    assert_eq!(list(&mut bench).counts[1], 1, "the Installed filter counts it");
    assert_ne!(standing(&mut bench), Standing::Absent);
    bench.press(Key::A);
    assert_eq!(pairs(&menu(&mut bench))[2], ("Remove", ""));
}

#[test]
fn a_press_that_opened_the_sheet_confirms_nothing() {
    let mut bench = placed("store-guard", &[lantern("")], &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    bench.press(Key::Y);
    assert!(asked(&mut bench).is_some());
    assert_eq!(bench.app.state.transfer_count(), 0);
    bench.press(Key::B);
    assert_eq!(asked(&mut bench), None);
    assert_eq!(on_card(&bench, LANTERN), None);
}

#[test]
fn an_update_replaces_the_apps_own_file_unasked() {
    let mut bench = placed("store-updates", &[lantern("")], &[("lantern.3dsx", b"one")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    assert_eq!(standing(&mut bench), Standing::Installed);
    publish(&mut bench);
    assert_eq!(standing(&mut bench), Standing::Update);
    let answer_of = Site::Body { bytes: b"two".to_vec(), length: Some(3) };
    bench.fake.host.sites.serve(&format!("{WEB}/lantern.3dsx"), answer_of);
    option(&mut bench, "Update");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.confirm.unwrap().label.as_str()), ("Update?", "Update"));
    assert_eq!(sheet.lines[0].text, "Replaces lantern.3dsx");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(asked(&mut bench), None, "its own file is no question");
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"two"[..]));
}

/// The undo space turned off.
fn no_undo() -> UndoSpace {
    UndoSpace::ALL.into_iter().find(|space| space.megabytes() == 0).unwrap()
}

/// Lantern whose first script also does `steps`.
fn with_steps(steps: &[String]) -> Made {
    let first = [download("lantern.3dsx", LANTERN)];
    Made { details: script("lantern.3dsx", &[&first, steps].concat()), ..lantern("") }
}

#[test]
fn a_named_start_up_file_is_warned_of_first_and_y_agrees_to_it() {
    let app = with_steps(&[download("menu.3dsx", "/boot.3dsx")]);
    let mut bench = placed("store-start-file", &[app], &[("lantern.3dsx", b"new"), ("menu.3dsx", b"menu")]);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.lines[0].text.as_str(), sheet.lines[0].tone), ("Changes a start-up file: boot.3dsx", Tone::Warn));
    assert_eq!(value(&page(&mut bench), "Start-up file"), Some("/boot.3dsx"));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert!(on_card(&bench, "/boot.3dsx").is_some());
}

#[test]
fn a_refused_script_shows_its_cause_and_does_not_run() {
    let refused = script("lantern.rar", &[step("downloadRom", &["file", "a"])]);
    let mut bench = placed("store-refused", &[lantern(&refused)], &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    let rows: Vec<_> =
        sheet.picks().iter().map(|row| (row.label.as_str(), row.value.as_str(), row.is_enabled)).collect();
    assert_eq!(rows, [("lantern.3dsx", "", true), ("lantern.rar", "Not offered", false)]);
    bench.press(Key::Down);
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.cursor, sheet.confirm.as_ref()), (1, None));
    assert_eq!((lines(&sheet)[0], sheet.lines[0].tone), ("Install step not supported", Tone::Bad));
    answer(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some());
    assert_eq!(bench.app.state.transfer_count(), 0);
    bench.press(Key::Up);
    assert!(prompt(&mut bench).confirm.is_some());
    // A tapped row counts from the first of all.
    bench.tap(Touch::Row(1));
    assert_eq!(prompt(&mut bench).cursor, 1);
}

#[test]
fn details_that_do_not_come_say_why_and_y_tries_again() {
    let mut bench = placed("store-unread", &[Made { name: "Lost Lantern", ..lantern("") }], &[]);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!(sheet.lines[0].tone, Tone::Bad);
    assert_eq!(sheet.confirm.unwrap().label, "Try again");
    let before = bench.fake.asked.lock().unwrap().len();
    answer(&mut bench, Key::Y);
    prompt(&mut bench);
    assert_eq!(bench.fake.asked.lock().unwrap().len(), before + 1);
}

#[test]
fn a_failed_runs_row_names_the_failure() {
    let mut bench = placed("store-failed", &[lantern("")], &[]);
    run(&mut bench, "Install");
    finish(&mut bench);
    let ended = bench.app.state.finished_installs();
    assert_eq!((ended.len(), ended[0].name.as_str()), (1, "Lantern Sync"));
    assert!(ended[0].failure.is_some());
    assert_eq!(on_card(&bench, LANTERN), None);
    assert_eq!(standing(&mut bench), Standing::Absent);
}

/// An app of one file, here and outdated.
fn outdated(name: &'static str, file: &'static str, details: String) -> Made {
    Made { name, version: "2.0", ids: "", files: file, details }
}

#[test]
fn details_offers_the_same_action_on_a() {
    let mut bench = placed("store-details", &[lantern("")], &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Details");
    let Bottom::Pager(pager) = bench.screens().1.body else { panic!("not Details") };
    assert_eq!(pager.header.map(|own| (own.key, own.label)), Some((Key::A, "Install".into())));
    bench.press(Key::A);
    assert_eq!(prompt(&mut bench).title, "Install?");
    bench.press(Key::B);
    assert!(matches!(bench.screens().1.body, Bottom::Pager(_)), "B closes the sheet alone");
}

/// Answers with `key` on a watching page.
fn answer_from_page(bench: &mut Bench, key: Key) {
    pass_guard(bench);
    let bit = Buttons::from(key);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
}

#[test]
fn an_app_ahead_of_the_table_tells_the_noted_version_when_installed_again() {
    let sd = crate::tests::card("store-ahead");
    sd.mkdirs("/3ds/lantern").unwrap();
    sd.write_all(LANTERN, b"new").unwrap();
    let note = format!("run\t\tLantern Sync\tlantern.3dsx\t1.3.0\t2099-02-01\t5\n+\t{LANTERN}\n");
    write_note(sd.as_ref(), &note);
    let mut bench = placed_over(sd, &[lantern("")], &[("lantern.3dsx", b"old")], &unchecked());
    option(&mut bench, "Install again");
    assert_eq!(prompt(&mut bench).name, "Lantern Sync 1.2.0");
    assert_eq!(value(&page(&mut bench), "Installed"), Some("1.3.0 · KGB's record"));
}

#[test]
fn a_page_may_install_but_changes_no_system_file_and_removes_nothing() {
    let app = with_steps(&[download("menu.3dsx", "/boot.3dsx")]);
    let mut bench = placed("store-page-guarded", &[app], &[]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some() && bench.app.store_runs().is_empty());
    answer_from_page(&mut bench, Key::B);
    assert_eq!(asked(&mut bench), None);

    let mut bench = placed("store-page", &[lantern("")], &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    answer_from_page(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"new"[..]));
    option(&mut bench, "Remove");
    prompt(&mut bench);
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some());
    assert!(on_card(&bench, LANTERN).is_some());
}

#[test]
fn another_stores_question_stands_above_what_the_script_does() {
    let mut bench = placed("store-extra", &[lantern("")], &[]);
    let wanted = wanted(bench.nav.store.homebrew.app(0).unwrap(), Running::of(&bench.app));
    let extra = Line::alone("Not checked by this app", Tone::Bad);
    let sheet = bench.nav.store.work.sheet(Kind::Run(Run::new(wanted, Some(extra))));
    bench.nav.open(Ask::Store(sheet));
    let sheet = prompt(&mut bench);
    assert_eq!(lines(&sheet), ["Not checked by this app", "Writes lantern.3dsx", "Downloads from example.com"]);
}
