//! The questions made of a title, lines and one confirm.

use server::platform::Power;
use ui::Label;
use ui::model::{Command, Key, Line, Prompt, Tone};
use ui::screens::{self, NameRoom};

use super::Ask;
use crate::language;
use crate::nav::files::counting::Counting;
use crate::nav::files::prompts::{self, Undone};
use crate::nav::system::test_crash;
use crate::nav::{link, nand, when_done};

/// A question about `name`; B keeps things as they are.
fn question(title: &str, name: &str, lines: Vec<Line>, yes: Label, is_dangerous: bool) -> Prompt {
    let buttons = (language::string(Label::ButtonKeep), language::string(yes));
    Prompt::question(title.into(), name.into(), lines, buttons, is_dangerous)
}

fn muted(text: String) -> Line {
    Line::new(text, Tone::Muted)
}

/// What a delete of `count` items, some `folders`, takes along.
fn leaving_lines(ask: &Ask, count: usize, folders: usize, bytes: u64) -> Vec<Line> {
    let (undone, icons) = match ask {
        Ask::Delete { undone, icons, .. } => (*undone, nand::icons_line(*icons)),
        _ => (Undone::Off, None),
    };
    // A folder's size is unread: warn by count.
    let line = match folders {
        0 => undone.frees().then(|| muted(language::fill(Label::PromptFrees, &[&language::size(bytes)]))),
        1 => Some(Line::new(language::string(Label::PromptFolderOne), Tone::Bad)),
        many => Some(Line::new(language::counted(Label::PromptFoldersMany, many), Tone::Bad)),
    };
    line.into_iter().chain(undone.line(count)).chain(icons).chain(tickets_lost(ask)).collect()
}

/// A question about nothing by name, with one muted line.
fn explained(title: Label, line: Label, confirm: Label, is_dangerous: bool) -> Prompt {
    question(language::text(title), "", vec![muted(language::string(line))], confirm, is_dangerous)
}

/// `ask` as shown; `is_busy` warns of work cut short.
#[optimize(size)]
pub(super) fn prompt(ask: &Ask, is_busy: bool) -> Option<Prompt> {
    // Leaving the app ends a running install.
    let leaving = || -> Vec<Line> {
        is_busy.then(|| Line::new(language::string(Label::PromptInstallRunning), Tone::Warn)).into_iter().collect()
    };
    Some(match ask {
        Ask::Delete { paths, folders, weight, .. } | Ask::ForgetUndo { paths, folders, weight, .. } => {
            let names: Vec<&str> = paths.iter().map(|path| server::paths::name(path)).collect();
            let title = match names.len() {
                1 => language::string(Label::PromptDeleteTitle),
                many => language::counted(Label::PromptDeleteMany, many),
            };
            let lines = leaving_lines(ask, paths.len(), *folders, weight.bytes);
            question(&title, &screens::listed_files(&names, language::locale()), lines, Label::ButtonDelete, true)
        }
        Ask::ShrinkUndo { name, leaving, .. } => {
            let title = if name.is_empty() { Label::PromptUndoOff } else { Label::PromptUndoSmaller };
            let mut lines = vec![Line::new(language::counted(Label::PromptUndoLeaving, leaving.entries), Tone::Bad)];
            if leaving.bytes > 0 {
                lines.push(muted(language::fill(Label::PromptFrees, &[&language::size(leaving.bytes)])));
            }
            question(language::text(title), name, lines, Label::ButtonDelete, true)
        }
        Ask::GamePatching { is_on, .. } => game_patching(*is_on),
        Ask::GamePatchingDone { is_on } => restart_for_patching(*is_on, leaving()),
        Ask::DeleteLong { paths, weight, undone } => prompts::delete_long(paths, *weight, *undone),
        Ask::Install { paths, deletes_source, charge, skipped, older, counts } => {
            install_ask(paths, *deletes_source, *charge, older.as_deref().or_else(|| counts.older()), skipped, counts)
        }
        Ask::Extract { path, contents, free, how } => prompts::extract(path, *contents, *free, *how),
        Ask::New { folder } => prompts::new_item(folder),
        Ask::Clash(clash) => clash.prompt(),
        Ask::Blocked { name, why } | Ask::BlockedThen { name, why, .. } => prompts::blocked(name, why),
        Ask::CancelJob { name, title, deletes_part, .. } => {
            let lost = deletes_part.then(|| Line::new(language::string(Label::PromptDownloadDeleted), Tone::Bad));
            question(language::text(*title), name, lost.into_iter().collect(), Label::ButtonCancelIt, true)
        }
        Ask::DeleteDownload { name, size, .. } => {
            let frees = muted(language::fill(Label::PromptFrees, &[&language::size(*size)]));
            let name = screens::file_name(name, NameRoom::Heading);
            question(language::text(Label::PromptDeleteDownload), &name, vec![frees], Label::ButtonDelete, true)
        }
        Ask::CancelUpdate => {
            question(language::text(Label::PromptCancelUpdate), "", vec![], Label::ButtonCancelIt, true)
        }
        Ask::CancelAll => explained(Label::PromptCancelAll, Label::PromptCancelAllLine, Label::ButtonCancelAll, true),
        Ask::StopServer { transfers } => {
            let running = || Line::new(language::counted(Label::PromptTransfersRunning, *transfers), Tone::Warn);
            Prompt {
                cancel: Command::new(Key::B, language::string(Label::ButtonCancel)),
                ..question(
                    language::text(Label::PromptStopServer),
                    "",
                    (*transfers > 0).then(running).into_iter().collect(),
                    Label::ButtonStop,
                    true,
                )
            }
        }
        Ask::Hold { leave, active, .. } => when_done::hold(*leave, *active),
        Ask::WhenDone(leave) => when_done::confirm(*leave),
        Ask::Restart(restart) => restart.prompt(),
        Ask::Release(release) => release.prompt(),
        Ask::Power(Power::Off) => {
            question(language::text(Label::PromptPowerOff), "", leaving(), Label::ButtonPowerOff, is_busy)
        }
        Ask::Power(_) => question(language::text(Label::PromptReboot), "", leaving(), Label::ButtonReboot, is_busy),
        Ask::Pending(n) => question(
            language::text(Label::PromptPendingTitle),
            &language::fill(Label::PromptUnfinished, &[&language::count(u64::from(*n))]),
            vec![],
            Label::ButtonRemove,
            true,
        ),
        Ask::TestCrash => test_crash::prompt(),
        Ask::EnableNand => nand::enable(),
        Ask::SignOutAll => explained(Label::PromptSignOutAll, Label::PromptSignOutAllLine, Label::ButtonSignOut, false),
        Ask::ChangeTitleData(change) => nand::title_data(change),
        Ask::BreakIcons { change, icons } => nand::icons(change, *icons),
        Ask::LinkFrom { last } => link::chooser(last.as_deref()),
        Ask::InstallLinks { links } => link::question(links),
        Ask::SaveChanges(unsaved) => unsaved.prompt(),
        Ask::ReplaceChanged(changed) => changed.prompt(),
        Ask::EditNand(entering) => entering.prompt(),
        Ask::DeletePlaylist { name, songs, .. } => delete_playlist(name, *songs),
        Ask::Uninstall(_)
        | Ask::Launch(_)
        | Ask::Export(_)
        | Ask::Restore(_)
        | Ask::Unlock(_)
        | Ask::Sweep(_)
        | Ask::AddStore(_)
        | Ask::Store(_) => return None,
    })
}

/// Whether game patching changes to `is_on`.
fn game_patching(is_on: bool) -> Prompt {
    let (title, effect, yes) = if is_on {
        (Label::PromptGamePatchingOn, Label::PromptGamePatchingModsOn, Label::ButtonTurnOn)
    } else {
        (Label::PromptGamePatchingOff, Label::PromptGamePatchingModsOff, Label::ButtonTurnOff)
    };
    let lines = vec![
        Line::new(language::string(effect), Tone::Plain),
        muted(language::string(Label::PromptGamePatchingNextStart)),
        muted(language::string(Label::PromptGamePatchingRosalinaUndo)),
    ];
    question(language::text(title), "", lines, yes, false)
}

/// The reboot that applies a saved value.
fn restart_for_patching(is_on: bool, busy: Vec<Line>) -> Prompt {
    let applied = if is_on { Label::PromptGamePatchingAppliedOn } else { Label::PromptGamePatchingAppliedOff };
    let lines = [
        Line::new(language::string(applied), Tone::Plain),
        muted(language::string(Label::PromptGamePatchingBeforeReboot)),
    ];
    let is_busy = !busy.is_empty();
    Prompt {
        cancel: Command::new(Key::B, language::string(Label::ButtonLater)),
        ..question(
            language::text(Label::PromptReboot),
            "",
            lines.into_iter().chain(busy).collect(),
            Label::ButtonReboot,
            is_busy,
        )
    }
}

/// Forgetting an entry with ticket copies says they are lost.
fn tickets_lost(ask: &Ask) -> Option<Line> {
    let Ask::ForgetUndo { tickets, .. } = ask else { return None };
    (*tickets > 0).then(|| Line::new(language::counted(Label::PromptTicketsLost, *tickets), Tone::Bad))
}

fn delete_playlist(name: &str, songs: usize) -> Prompt {
    let lines = vec![
        muted(language::counted(Label::CountSongs, songs)),
        muted(language::string(Label::PromptPlaylistFilesStay)),
    ];
    question(language::text(Label::PromptDeletePlaylist), name, lines, Label::ButtonDelete, true)
}

fn install_ask(
    paths: &[String],
    deletes_source: bool,
    charge: Option<u8>,
    older: Option<&str>,
    skipped: &[String],
    counts: &Counting,
) -> Prompt {
    let told = (charge, older, counts.seeded());
    let mut prompt = prompts::install(paths, deletes_source, told, skipped, counts.count(), counts.save());
    if counts.has_own() {
        // The file's name may tell of a game.
        prompt.lines.insert(0, Line::new(language::counted(Label::PromptOwnPackage, paths.len()), Tone::Warn));
    }
    prompt
}
