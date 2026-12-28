//! Launching a `.3dsx` through Luma3DS's homebrew loader.

use std::io;
use std::sync::atomic::Ordering;

use server::loader::{FORGET, LAUNCHER_TITLE, Target};
use server::lock::LockExt;
use server::platform::{Media, Named, Power};
use server::state::{Job, Kind, Reach, Subject};
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};
use ui::model::{Bottom, Key, Prompt, Tab, TitleLine, Tone, Top, Touch};

use super::{Launch, Start};
use crate::language;
use crate::nav::Flow;
use crate::nav::files::actions::{Action, position};
use crate::nav::tests::{choose, confirm, files, listed, on, prompt, select, words};
use crate::platform::Platform;
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

mod ds;
mod installed;
mod names;
mod partial;
mod retro;

const TOOL: &str = "/3ds/Tool.3dsx";
/// The Homebrew filter's place among the chips.
pub(in crate::nav::titles) const HOMEBREW_CHIP: usize = 6;
/// Launch's place in a `.3dsx` file's menu.
const LAUNCH_ROW: usize = 0;
const SOME_GAME: u64 = 0x0004_0000_0005_5D00;
/// More rows than any of these lists holds.
const ROWS_MAX: usize = 8;

/// What a Mac leaves beside each file it copies.
const SIDECAR: &[u8] = b"\0\x05\x16\x07\0\x02\0\0Mac OS X        \0\0\0\0\0\0\0\0\0\0";

/// A whole `.3dsx`: header, relocation headers, segments, two relocations.
pub(in crate::nav::titles) fn program() -> Vec<u8> {
    let le = |words: &[u32]| words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<u8>>();
    let head = [b"3DSX".as_slice(), &[0x20, 0, 8, 0], &[0; 8]].concat();
    // The sizes and bss; then each segment's two table counts.
    [head, le(&[16, 8, 12, 4]), le(&[1, 1, 0, 0, 0, 0]), vec![0; 32], [0, 0, 1, 0].repeat(2)].concat()
}

/// A title manager holding `builds`.
pub(in crate::nav::titles) struct Shelf(pub Vec<Build>);

impl TitleSource for Shelf {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        Ok(self.0.iter().copied().filter(|build| build.media == media).collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.0.iter().find(|build| build.id == id && build.media == media).copied())
    }

    fn named(&self, _build: &Build) -> io::Result<Named> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }
}

/// Lists `ids` as installed on the SD card.
pub(in crate::nav::titles) fn installed(bench: &Bench, ids: &[u64]) {
    let builds = ids.iter().map(|id| Build { id: *id, media: Media::Sd, version: 0, size: 0 }).collect();
    bench.fake.listing().list(&Shelf(builds), None).unwrap();
}

/// The Titles tab on `TOOL`, the loader answering, `ids` installed.
fn on_tool(name: &str, ids: &[u64]) -> Bench {
    holding(name, ids, &program())
}

/// Like `on_tool`, with `bytes` in the file.
fn holding(name: &str, ids: &[u64], bytes: &[u8]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.write_all(TOOL, bytes).unwrap();
    bench.fake.loader.locked().answers = true;
    installed(&bench, ids);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    // One frame reads the files, the next takes them.
    bench.screens();
    pick(&mut bench, "Tool.3dsx");
    bench
}

/// Moves the Titles cursor down to the row named `name`.
pub(in crate::nav::titles) fn pick(bench: &mut Bench, name: &str) {
    for _ in 0..ROWS_MAX {
        if selected(bench) == name {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("no row named {name}");
}

/// The name on the card of the selected row.
pub(in crate::nav::titles) fn selected(bench: &mut Bench) -> String {
    let (_, bottom) = bench.screens();
    let Bottom::TitlePanel(panel) = bottom.body else { panic!("not the title card") };
    panel.item.map_or_default(|item| item.name)
}

/// The menu's row names and whether each acts.
pub(in crate::nav::titles) fn menu(bench: &mut Bench) -> Vec<(String, bool)> {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    menu.rows.rows.iter().map(|row| (row.name.clone(), row.is_enabled)).collect()
}

/// Launch chosen from the `.3dsx` row's menu.
fn launch(bench: &mut Bench) {
    bench.press(Key::A);
    assert_eq!(menu(bench)[LAUNCH_ROW], (language::string(ui::Label::TitleLaunch), true));
    bench.tap(Touch::Row(LAUNCH_ROW));
}

/// The Open cell of the Options grid for `name`.
fn open_cell(bench: &mut Bench, name: &str) -> (String, bool) {
    select(bench, name);
    bench.press(Key::X);
    let (_, bottom) = bench.screens();
    let Bottom::Grid(grid) = bottom.body else { panic!("not the Options grid") };
    let cell = &grid.cells[position(Action::Open)];
    (cell.label.clone(), cell.is_enabled)
}

fn powered(bench: &Bench) -> Vec<Power> {
    bench.fake.host.power.locked().clone()
}

#[test]
fn an_installed_app_tells_the_loader_the_file_then_starts_the_launcher_title() {
    let mut bench = on_tool("launch-installed", &[SOME_GAME, LAUNCHER_TITLE]);
    launch(&mut bench);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str()), ("Launch?", "Tool.3dsx"));
    assert_eq!(
        lines,
        [language::string(ui::Label::PromptLaunchHomebrew), language::string(ui::Label::PromptLaunchClosesOpens)]
    );
    assert!(bench.fake.loader.locked().told.is_empty(), "nothing is told before the answer");
    assert!(matches!(confirm(&mut bench), Flow::Stay));
    let target = Target::new(bench.app.sd.as_ref(), TOOL).unwrap();
    let told = [target.file(), target.arguments()].map(|message| (message.header, message.bytes.to_vec()));
    assert_eq!(bench.fake.loader.locked().told, told);
    assert_eq!(powered(&bench), [Power::Launch(LAUNCHER_TITLE, Media::Sd)]);
    assert_eq!(bench.logged(), format!("LAUNCH {TOOL}"));
}

#[test]
fn a_3dsx_app_starts_itself_again_as_the_loaders_title() {
    let mut bench = on_tool("launch-as-3dsx", &[]);
    bench.fake.runs_as_homebrew.store(true, Ordering::Relaxed);
    launch(&mut bench);
    confirm(&mut bench);
    assert_eq!(bench.fake.loader.locked().told.len(), 2);
    assert_eq!(powered(&bench), [Power::Chainload]);
}

/// A question's lines, each with its tone.
fn toned(prompt: Prompt) -> Vec<(String, Tone)> {
    prompt.lines.into_iter().map(|line| (line.text, line.tone)).collect()
}

/// The warning lines a launch adds for `jobs` running.
fn cancelled(jobs: &str) -> [(String, Tone); 2] {
    [("Warning".to_string(), Tone::Warn), (format!("Still running jobs: {jobs}, will be cancelled."), Tone::Muted)]
}

#[test]
fn a_3dsx_question_warns_that_running_jobs_will_be_cancelled() {
    let mut bench = on_tool("launch-jobs", &[LAUNCHER_TITLE]);
    let running = bench.app.state.begin(Job::new(Kind::Download, Subject::Name("Big.cia".into())), 0, Reach::Anywhere);
    launch(&mut bench);
    let asked = prompt(&mut bench);
    assert!(asked.facts.is_empty() && asked.is_dangerous, "the warning is lines, and ending a job warns");
    let said = toned(asked);
    assert_eq!(said.len(), 4);
    assert_eq!(said[2..], cancelled("1"));
    drop(running);
}

#[test]
fn a_title_question_says_the_jobs_running_in_the_languages_numbers() {
    let ask = |jobs| {
        let title =
            Launch { name: "Quarry Hunters".into(), start: Start::Title(SOME_GAME, Media::Sd), icon: None, jobs };
        let asked = title.prompt();
        assert!(asked.facts.is_empty() && asked.is_dangerous == (jobs > 0), "{jobs} jobs");
        toned(asked)
    };
    let closes = (language::string(ui::Label::PromptLaunchCloses), Tone::Muted);
    assert_eq!(ask(0), std::slice::from_ref(&closes), "no job: only the one line");
    for (jobs, said) in [(1, "1"), (3, "3"), (1234, "1,234")] {
        let lines = ask(jobs);
        assert_eq!((lines[0].clone(), lines[1..].to_vec()), (closes.clone(), cancelled(said).to_vec()));
    }
}

#[test]
fn only_a_3dsx_question_says_it_needs_the_launcher() {
    let title =
        Launch { name: "Quarry Hunters".into(), start: Start::Title(SOME_GAME, Media::Sd), icon: None, jobs: 0 };
    let closes = (language::string(ui::Label::PromptLaunchCloses), Tone::Muted);
    assert_eq!(toned(title.prompt()), [closes], "an installed title's question is as it was");
    let mut bench = on_tool("launch-through", &[LAUNCHER_TITLE]);
    launch(&mut bench);
    let words = ["This is .3dsx homebrew, requires Homebrew Launcher", "Closes KGB and opens the launcher"];
    assert_eq!(toned(prompt(&mut bench)), words.map(|text| (text.to_string(), Tone::Muted)));
}

#[test]
fn each_refusal_names_its_own_cause() {
    let cases = [
        ("launch-no-loader", false, false, "Homebrew loader not answering"),
        ("launch-no-launcher", true, false, "No Homebrew Launcher title installed"),
    ];
    for (name, answers, runs_as_homebrew, cause) in cases {
        let mut bench = on_tool(name, &[SOME_GAME]);
        bench.fake.loader.locked().answers = answers;
        bench.fake.runs_as_homebrew.store(runs_as_homebrew, Ordering::Relaxed);
        launch(&mut bench);
        let asked = prompt(&mut bench);
        let (title, _, lines) = words(&asked);
        assert_eq!((title.as_str(), lines[0].as_str()), ("Cannot launch", cause), "{name}");
        assert!(asked.confirm.is_none(), "a refusal only goes back");
        bench.press(Key::B);
        assert!(powered(&bench).is_empty() && bench.fake.loader.locked().told.is_empty());
    }
}

#[test]
fn a_refused_message_leaves_the_app_running_and_says_why() {
    let mut bench = on_tool("launch-refused", &[LAUNCHER_TITLE]);
    launch(&mut bench);
    bench.fake.loader.locked().refuses = true;
    assert!(matches!(confirm(&mut bench), Flow::Stay));
    assert!(powered(&bench).is_empty(), "no jump is asked for");
    assert!(bench.logged().starts_with(&format!("LAUNCH {TOOL}: ")), "{}", bench.logged());
    bench.fake.loader.locked().refuses = false;
    bench.fake.host.power.locked().push(Power::Off);
    launch(&mut bench);
    confirm(&mut bench);
    let told = bench.fake.loader.locked().told.clone();
    assert_eq!(told.last(), Some(&(FORGET.header, FORGET.bytes.to_vec())), "a refused jump forgets the file");
}

#[test]
fn files_offers_launch_in_place_of_open_for_a_3dsx_on_the_sd_card() {
    let mut bench = files("launch-files", &["Tool.3dsx", "notes.txt"]);
    bench.app.sd.write_all("/Tool.3dsx", &program()).unwrap();
    bench.fake.loader.locked().answers = true;
    bench.fake.runs_as_homebrew.store(true, Ordering::Relaxed);
    assert_eq!(open_cell(&mut bench, "notes.txt"), ("Open".to_string(), true));
    bench.press(Key::B);
    assert_eq!(open_cell(&mut bench, "Tool.3dsx"), ("Launch".to_string(), true));
    bench.press(Key::B);
    choose(&mut bench, "Tool.3dsx", Action::Open);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str(), lines.len()), ("Launch?", "Tool.3dsx", 2));
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Chainload]);
}

/// The refusal's cause and way out.
fn refused(bench: &mut Bench) -> (String, String) {
    let asked = prompt(bench);
    let (title, _, lines) = words(&asked);
    assert_eq!(title, "Cannot launch");
    assert!(asked.confirm.is_none(), "a refusal only goes back");
    bench.press(Key::B);
    assert!(powered(bench).is_empty() && bench.fake.loader.locked().told.is_empty());
    (lines[0].clone(), lines[1].clone())
}

/// The Titles list's row names.
pub(in crate::nav::titles) fn shown(bench: &mut Bench) -> Vec<String> {
    let (top, _) = bench.screens();
    let Top::Titles(list) = top.body else { panic!("not the Titles list") };
    let name = |line: &TitleLine| match line {
        TitleLine::Title(row) => Some(row.name.clone()),
        TitleLine::Section { .. } => None,
    };
    list.rows.rows.iter().filter_map(name).collect()
}

/// The two lines a broken file's refusal shows.
fn broken(code: &str, words: &str) -> (String, String) {
    ("This .3dsx homebrew is broken:".into(), format!("{code} · {words}"))
}

#[test]
fn a_file_that_is_no_3dsx_program_is_refused_with_its_code_and_the_loader_hears_nothing() {
    let whole = program();
    let wrong_magic = [b"3DSY".as_slice(), &whole[4..]].concat();
    let mut wrapping = whole.clone();
    wrapping[20..24].copy_from_slice(&0xFFFF_F001u32.to_le_bytes());
    let short = "Shorter than its header";
    let cases = [
        ("launch-empty", Vec::new(), broken("3DSX-1", short), "3DSX-1, has 0B of 32B"),
        ("launch-three-bytes", b"3DS".to_vec(), broken("3DSX-1", short), "3DSX-1, has 3B of 32B"),
        ("launch-cut-header", whole[..31].to_vec(), broken("3DSX-1", short), "3DSX-1, has 31B of 32B"),
        ("launch-wrong-magic", wrong_magic, broken("3DSX-2", "Not a 3DSX file"), "3DSX-2"),
        ("launch-sidecar", SIDECAR.to_vec(), broken("3DSX-2", "Not a 3DSX file"), "3DSX-2"),
        ("launch-wrapping-size", wrapping, broken("3DSX-3", "Impossible sizes"), "3DSX-3"),
        (
            "launch-cut-counts",
            whole[..50].to_vec(),
            broken("3DSX-4", "Ends inside its relocation counts"),
            "3DSX-4, has 50B of 56B",
        ),
        ("launch-cut-code", whole[..60].to_vec(), broken("3DSX-5", "Ends inside its code"), "3DSX-5, has 60B of 72B"),
        (
            "launch-cut-rodata",
            whole[..75].to_vec(),
            broken("3DSX-6", "Ends inside its read-only data"),
            "3DSX-6, has 75B of 80B",
        ),
        ("launch-cut-data", whole[..85].to_vec(), broken("3DSX-7", "Ends inside its data"), "3DSX-7, has 85B of 88B"),
        (
            "launch-cut-end",
            whole[..whole.len() - 1].to_vec(),
            broken("3DSX-8", "Ends inside its relocation tables"),
            "3DSX-8, has 95B of 96B",
        ),
    ];
    for (name, bytes, lines, logged) in cases {
        let mut bench = holding(name, &[LAUNCHER_TITLE], &bytes);
        launch(&mut bench);
        assert_eq!(bench.logged(), format!("LAUNCH {TOOL}: {logged}"), "{name}");
        assert_eq!(refused(&mut bench), lines, "{name}");
    }
}

#[test]
fn only_a_broken_file_is_logged_when_the_question_refuses() {
    let mut bench = on_tool("launch-unlogged", &[SOME_GAME]);
    bench.fake.loader.locked().answers = false;
    let before = bench.logged();
    launch(&mut bench);
    assert_eq!(refused(&mut bench), ("Homebrew loader not answering".into(), "Update Luma3DS".into()));
    assert_eq!(bench.logged(), before, "no loader, nothing logged");
}

#[test]
fn a_file_gone_or_changed_since_the_list_was_read_is_not_told() {
    let mut bench = on_tool("launch-changed", &[LAUNCHER_TITLE]);
    launch(&mut bench);
    prompt(&mut bench);
    bench.app.sd.write_all(TOOL, SIDECAR).unwrap();
    assert!(matches!(confirm(&mut bench), Flow::Stay));
    assert!(powered(&bench).is_empty() && bench.fake.loader.locked().told.is_empty());
    assert_eq!(bench.logged(), format!("LAUNCH {TOOL}: 3DSX-2"), "the check at the answer logs its code too");
    bench.app.sd.remove_file(TOOL).unwrap();
    launch(&mut bench);
    assert_eq!(refused(&mut bench), ("Not found".into(), "Check the path".into()));
}

#[test]
fn sidecar_and_dot_named_files_are_not_listed_as_apps() {
    let mut bench = on("launch-dotted", Tab::Home);
    let files = [
        ("/3ds/ftpd.3dsx", program()),
        ("/3ds/._ftpd.3dsx", SIDECAR.to_vec()),
        ("/3ds/.hidden.3dsx", program()),
        ("/3ds/Checkpoint/Checkpoint.3dsx", program()),
        ("/3ds/Checkpoint/._Checkpoint.3dsx", SIDECAR.to_vec()),
        ("/3ds/.Trashes/Old.3dsx", program()),
    ];
    for (path, bytes) in files {
        bench.app.sd.mkdirs(server::paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, &bytes).unwrap();
    }
    installed(&bench, &[]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    bench.screens();
    let mut names = shown(&mut bench);
    names.sort();
    assert_eq!(names, ["Checkpoint.3dsx", "ftpd.3dsx"]);
}

#[test]
fn open_on_a_sidecar_in_files_is_refused_and_a_dot_name_is_listed_only_on_request() {
    let names = ["Tool.3dsx", "._Tool.3dsx", ".hidden.3dsx"];
    let mut plain = files("launch-files-plain", &names);
    assert_eq!(listed(&mut plain), ["3ds", "Tool.3dsx"]);
    let mut settings = answered();
    settings.files.has_hidden = true;
    let mut bench = Bench::new("launch-files-dotted", Some(&settings));
    bench.app.sd.write_all("/Tool.3dsx", &program()).unwrap();
    bench.app.sd.write_all("/._Tool.3dsx", SIDECAR).unwrap();
    bench.app.sd.write_all("/.hidden.3dsx", b"data").unwrap();
    bench.fake.loader.locked().answers = true;
    bench.fake.runs_as_homebrew.store(true, Ordering::Relaxed);
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    assert_eq!(listed(&mut bench).len(), names.len() + 1, "the folder and the three files");
    let cases = [("._Tool.3dsx", "3DSX-2", "Not a 3DSX file"), (".hidden.3dsx", "3DSX-1", "Shorter than its header")];
    for (name, code, words) in cases {
        choose(&mut bench, name, Action::Open);
        assert_eq!(refused(&mut bench), broken(code, words), "{name}");
    }
}
