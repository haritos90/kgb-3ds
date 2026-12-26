//! Every question leaves its answer keys below.

use server::config::registry::{ENTRIES, Value};
use server::failure::Failure;
use server::files::Weight;
use server::platform::{Media, Power};
use server::storage::{Change, OnClash, Unpack};
use server::titles::export::{Source, Wanted};
use server::titles::unused::Share;
use server::undo::Leaving;
use ui::Label;
use ui::model::{Key, Prompt};

use crate::app::App;
use crate::nav::confirm::Ask;
use crate::nav::control;
use crate::nav::files::clash::Clash;
use crate::nav::files::counting::Counting;
use crate::nav::files::edit::{Changed, Entering, Then, Unsaved};
use crate::nav::files::prompts::{Blocked, Undone};
use crate::nav::release::Release;
use crate::nav::restart::Restart;
use crate::nav::store::Sheet as StoreSheet;
use crate::nav::store::adding::Adding;
use crate::nav::system::Sweep;
use crate::nav::titles::uninstall::Sheet;
use crate::nav::titles::{Export, Launch, Restore};
use crate::nav::unlock::{Gate, Unlock};
use crate::nav::when_done::Leave;
use crate::tests::{Bench, answered};

fn change() -> Change {
    Change::Move { sources: vec!["/from/file".into()], target: "/to".into(), on_clash: OnClash::Fail }
}

fn every_ask(app: &App) -> Vec<Ask> {
    let unlock = match Gate::of(app, change()) {
        Gate::Shut(unlock) => unlock,
        Gate::Open(_) => panic!("the test question needs an unlock"),
    };
    let undo = ENTRIES.iter().find(|entry| entry.key == "undo_space").unwrap();
    vec![
        Ask::Uninstall(Sheet {
            name: String::new(),
            icon: None,
            ticks: Vec::new(),
            game: None,
            icons: Some(0),
            expected: None,
        }),
        Ask::Launch(Launch::for_hint_test()),
        Ask::GamePatching { is_on: true, expected: Box::default() },
        Ask::GamePatchingDone { is_on: true },
        Ask::Export(Export {
            source: Source { id: 0, media: Media::Sd, name: String::new() },
            icon: None,
            wanted: Wanted { icon: true, exefs: true },
        }),
        Ask::Restore(Restore::for_hint_test()),
        Ask::Delete {
            paths: vec!["/file".into()],
            folders: 0,
            weight: Weight::default(),
            undone: Undone::Off,
            unweighed: None,
            icons: Some(0),
        },
        Ask::DeleteLong { paths: vec!["/file".into()], weight: Weight::default(), undone: Undone::Off },
        Ask::Install {
            paths: vec!["/game.cia".into()],
            deletes_source: false,
            charge: None,
            skipped: Vec::new(),
            older: None,
            counts: Counting::default(),
        },
        Ask::Extract { path: "/archive.zip".into(), contents: None, free: None, how: Unpack::default() },
        Ask::New { folder: "/folder".into() },
        Ask::Clash(Clash::for_test("file")),
        Ask::Blocked { name: "file".into(), why: Blocked::Unreadable },
        Ask::BlockedThen { name: "file".into(), why: Blocked::Unreadable, then: Box::new(Ask::CancelAll) },
        Ask::CancelJob { id: 0, name: "file".into(), title: Label::JobDelete, deletes_part: false },
        Ask::CancelJob { id: 0, name: "file".into(), title: Label::PromptCancelInstall, deletes_part: true },
        Ask::DeleteDownload { id: "A1".into(), name: "game.cia".into(), size: 1024 },
        Ask::ForgetUndo { id: 0, paths: vec!["/file".into()], folders: 0, weight: Weight::default(), tickets: 0 },
        Ask::ShrinkUndo {
            entry: undo,
            value: Value::Choice(0),
            name: String::new(),
            leaving: Leaving { entries: 1, bytes: 1 },
        },
        Ask::CancelUpdate,
        Ask::CancelAll,
        Ask::StopServer { transfers: 1 },
        Ask::Hold { leave: Leave::PowerOff, jobs: Vec::new(), active: 1 },
        Ask::WhenDone(Leave::PowerOff),
        Ask::Restart(Box::new(Restart::for_hint_test(app))),
        Ask::Release(Release::for_hint_test(false)),
        Ask::Release(Release::for_hint_test(true)),
        Ask::Power(Power::Off),
        Ask::Pending(1),
        Ask::Sweep(Sweep::Tickets { plain: Vec::new(), purchases: Vec::new(), share: Share { now: 1, later: 0 } }),
        Ask::Sweep(Sweep::Purchases { plain: Vec::new(), purchases: Vec::new() }),
        Ask::Sweep(Sweep::Mods { folders: Vec::new(), summary: String::new(), keeps: true }),
        Ask::TestCrash,
        Ask::EnableNand,
        Ask::SignOutAll,
        Ask::ChangeTitleData(change()),
        Ask::BreakIcons { change: change(), icons: 1 },
        Ask::Unlock(unlock),
        Ask::LinkFrom { last: None },
        Ask::AddStore(Adding::From),
        Ask::AddStore(Adding::This("https://apps.example.com/shelf.unistore".into())),
        Ask::AddStore(Adding::Refused {
            name: "apps.example.com".into(),
            link: None,
            fault: Failure::StoresFull.into(),
        }),
        Ask::InstallLinks { links: vec!["http://192.168.1.20/game.cia".into()] },
        Ask::SaveChanges(Unsaved::new(app, "/file", Then::Close)),
        Ask::ReplaceChanged(Changed::for_test("/file")),
        Ask::EditNand(Entering::for_test("/file")),
        Ask::DeletePlaylist { id: "u-1".into(), name: "Road".into(), songs: 3 },
        Ask::Store(StoreSheet::for_hint_test()),
    ]
}

fn variant(ask: &Ask) -> &'static str {
    match ask {
        Ask::Uninstall(_) => "Uninstall",
        Ask::Launch(_) => "Launch",
        Ask::GamePatching { .. } => "GamePatching",
        Ask::GamePatchingDone { .. } => "GamePatchingDone",
        Ask::Export(_) => "Export",
        Ask::Restore(_) => "Restore",
        Ask::Delete { .. } => "Delete",
        Ask::DeleteLong { .. } => "DeleteLong",
        Ask::Install { .. } => "Install",
        Ask::Extract { .. } => "Extract",
        Ask::New { .. } => "New",
        Ask::Clash(_) => "Clash",
        Ask::Blocked { .. } => "Blocked",
        Ask::BlockedThen { .. } => "BlockedThen",
        Ask::CancelJob { .. } => "CancelJob",
        Ask::DeleteDownload { .. } => "DeleteDownload",
        Ask::ForgetUndo { .. } => "ForgetUndo",
        Ask::ShrinkUndo { .. } => "ShrinkUndo",
        Ask::CancelUpdate => "CancelUpdate",
        Ask::CancelAll => "CancelAll",
        Ask::StopServer { .. } => "StopServer",
        Ask::Hold { .. } => "Hold",
        Ask::WhenDone(_) => "WhenDone",
        Ask::Restart(_) => "Restart",
        Ask::Release(_) => "Release",
        Ask::Power(_) => "Power",
        Ask::Pending(_) => "Pending",
        Ask::Sweep(_) => "Sweep",
        Ask::TestCrash => "TestCrash",
        Ask::EnableNand => "EnableNand",
        Ask::SignOutAll => "SignOutAll",
        Ask::ChangeTitleData(_) => "ChangeTitleData",
        Ask::BreakIcons { .. } => "BreakIcons",
        Ask::Unlock(_) => "Unlock",
        Ask::LinkFrom { .. } => "LinkFrom",
        Ask::AddStore(_) => "AddStore",
        Ask::InstallLinks { .. } => "InstallLinks",
        Ask::SaveChanges(_) => "SaveChanges",
        Ask::ReplaceChanged(_) => "ReplaceChanged",
        Ask::EditNand(_) => "EditNand",
        Ask::DeletePlaylist { .. } => "DeletePlaylist",
        Ask::Store(_) => "Store",
    }
}

fn button_keys(prompt: &Prompt) -> Vec<Key> {
    let commands = [Some(&prompt.cancel), prompt.second(), prompt.confirm.as_ref()];
    let mut keys: Vec<Key> = commands.into_iter().flatten().map(|own| own.key).collect();
    keys.extend(prompt.choice_buttons().iter().filter_map(|own| own.key));
    keys
}

#[test]
fn every_questions_key_line_leaves_keys_to_its_buttons() {
    let bench = Bench::new("every-question-hints", Some(&answered()));
    for ask in every_ask(&bench.app) {
        let name = variant(&ask);
        let needs_prompt = !matches!(ask, Ask::Unlock(_));
        let prompt = ask.prompt(false);
        assert_eq!(prompt.is_some(), needs_prompt, "{name}: question model");
        let hints = if needs_prompt {
            control::prompt_hints(prompt.as_ref().unwrap(), ask.short_confirm())
        } else {
            Unlock::hints()
        };
        let buttons = prompt.as_ref().map_or_default(button_keys);
        let repeated: Vec<Key> = hints
            .iter()
            .flat_map(|hint| hint.keys.iter().copied())
            .filter(|key| !matches!(key, Key::A | Key::B) && buttons.contains(key))
            .collect();
        assert!(repeated.is_empty(), "{name}: repeated {repeated:?}");
    }
}
