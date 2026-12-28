//! The open prompt: its input, and its model kept.

use std::mem;
use std::sync::Arc;
use std::time::Instant;

use ui::model::{Choice, Key, Line, Prompt, Tab, Tone};
use ui::screens::Press;
use ui::{Label, Language};

use super::confirm::Ask;
use super::files::prompts::Unweighed;
use super::{Flow, Keys, LoneKeys, Nav};
use crate::app::App;
use crate::language;
use crate::period::CONFIRM_GUARD;
use crate::platform::UpdateStage;

/// What a shown prompt was built from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Makings {
    /// Moves whenever the ask may have changed.
    stamp: u32,
    cursor: usize,
    is_writing: bool,
    has_unsaved_lists: bool,
    language: Language,
}

/// What takes the first tab's keys.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Holder {
    /// The tab itself; any other tab counts as this.
    Tab,
    Options,
    /// A prompt, list or page over it.
    Cover,
}

/// The lit row after the pad steps; Cancel comes last.
fn stepped(buttons: &[Choice], row: usize, step: i32) -> usize {
    let open: Vec<usize> = (0..=buttons.len()).filter(|at| buttons.get(*at).is_none_or(|own| own.is_enabled)).collect();
    let at = open.iter().position(|own| *own == row).unwrap_or(0) as i32;
    open[(at + step).rem_euclid(open.len() as i32) as usize]
}

/// Whether A came from the pad, not a tap.
fn is_on_pad(keys: &Keys) -> bool {
    keys.is_pressed(Key::A) && !keys.is_touched()
}

/// The key pressed; the pad's A means the lit button.
fn pressed_key(buttons: &[Choice], lit: usize, keys: &Keys) -> Option<Key> {
    if is_on_pad(keys) {
        return buttons.get(lit).and_then(|own| own.key);
    }
    buttons.iter().filter(|own| own.is_enabled).filter_map(|own| own.key).find(|key| keys.is_pressed(*key))
}

/// Whether cancelling `ask` does more than close it.
fn cancel_acts(ask: &Ask) -> bool {
    match ask {
        Ask::BlockedThen { .. } => true,
        Ask::Release(release) => release.is_declinable(),
        Ask::Restart(restart) => restart.reopens_nand(),
        _ => false,
    }
}

impl Nav {
    /// Choice buttons answer their keys, and A the lit one.
    fn press_choice(&mut self, app: &mut App, keys: &Keys, buttons: &[Choice], is_guarded: bool) -> Flow {
        self.ask_row = stepped(buttons, self.ask_row, keys.up_down);
        if is_guarded {
            return Flow::Stay;
        }
        let pressed = pressed_key(buttons, self.ask_row, keys);
        match (pressed, self.ask.take()) {
            (Some(key), Some(ask)) => self.chosen(app, ask, key),
            // A on Cancel cancels.
            (None, _) if is_on_pad(keys) => Flow::Stay,
            (_, kept) => {
                self.ask = kept;
                Flow::Stay
            }
        }
    }

    /// The key of the button `keys` would press, if any.
    pub(super) fn choice_pressed(&self, buttons: &[Choice], keys: &Keys) -> Option<Key> {
        pressed_key(buttons, stepped(buttons, self.ask_row, keys.up_down), keys)
    }

    pub(super) fn open(&mut self, ask: Ask) {
        self.music.stay_open();
        self.ask = Some(ask);
        self.ask_row = 0;
        self.is_ask_typed = false;
        self.guard();
        self.ask_changed();
    }

    /// What is asked changed: only a later press answers it.
    pub(super) fn guard(&mut self) {
        (self.ask_since, self.is_ask_fresh) = (Instant::now(), true);
    }

    /// Whether presses may still be meant for what was there.
    pub(super) fn is_guarded(&self) -> bool {
        self.ask_since.elapsed() < CONFIRM_GUARD
    }

    fn holder(&self, app: &App) -> Holder {
        let is_covered = self.ask.is_some()
            || self.qr.is_some()
            || self.notes.is_some()
            || self.scan.is_open()
            || self.is_typing_link
            || self.setup.is_asking()
            || self.plan.controls().is_some()
            || self.plan.counting().is_some()
            || self.update_stage(app) != UpdateStage::Idle;
        match self.tab {
            Tab::Home if is_covered => Holder::Cover,
            Tab::Home if self.home.has_options() => Holder::Options,
            _ => Holder::Tab,
        }
    }

    /// Guards the Options as they open, the tab once bare.
    pub(super) fn follow_holder(&mut self, app: &App) {
        let holder = self.holder(app);
        if mem::replace(&mut self.holder, holder) != holder && holder != Holder::Cover {
            self.guard();
        }
    }

    /// Drops the button and finger down since before the prompt.
    pub fn drop_presses(&mut self, lone: &mut LoneKeys, press: &mut Press) {
        if mem::take(&mut self.is_ask_fresh) {
            lone.forget();
            press.forget();
        }
    }

    /// The ask may differ now; its prompt is built again.
    pub(super) fn ask_changed(&mut self) {
        self.ask_stamp = self.ask_stamp.wrapping_add(1);
    }

    /// The open prompt, built again only when its makings changed.
    pub(super) fn prompt(&mut self, is_writing: bool) -> Option<Arc<Prompt>> {
        let Some(ask) = &self.ask else {
            self.shown_prompt = None;
            return None;
        };
        let has_unsaved_lists = ask.is_closing() && self.music.has_unsaved_lists();
        let makings = Makings {
            stamp: self.ask_stamp,
            cursor: self.ask_row,
            is_writing,
            has_unsaved_lists,
            language: language::current(),
        };
        if let Some((kept, prompt)) = &self.shown_prompt
            && *kept == makings
        {
            return Some(prompt.clone());
        }
        let mut prompt = Prompt { cursor: self.ask_row, ..ask.prompt(is_writing)? };
        if has_unsaved_lists {
            let unsaved = Line::alone(language::string(Label::PromptPlaylistsUnsaved), Tone::Warn);
            // A full card gives up the line that says least.
            let least = match ask {
                Ask::Hold { .. } => prompt.lines.last_mut(),
                Ask::Launch(_) => prompt.lines.iter_mut().find(|line| line.tone == Tone::Warn),
                _ => None,
            };
            match least {
                Some(least) => *least = unsaved,
                None => prompt.lines.push(unsaved),
            }
        }
        let prompt = Arc::new(prompt);
        self.shown_prompt = Some((makings, prompt.clone()));
        Some(prompt)
    }

    /// Its confirm key confirms, B cancels; ticks take the pad.
    pub(super) fn prompt_input(&mut self, app: &mut App, keys: &Keys) -> Flow {
        let is_typed = self.is_ask_typed;
        let flow = self.answer_prompt(app, keys);
        // What an answer asks next is about the same text.
        self.is_ask_typed = is_typed && self.ask.is_some();
        self.ask_changed();
        flow
    }

    #[optimize(size)]
    fn answer_prompt(&mut self, app: &mut App, keys: &Keys) -> Flow {
        if matches!(self.ask, Some(Ask::Install { .. })) {
            self.check_ask(app);
        }
        self.ask = match self.ask.take() {
            Some(Ask::Store(sheet)) => return self.sheet_input(app, sheet, keys),
            other => other,
        };
        // Only an unlock has no prompt.
        let Some(prompt) = self.prompt(app.state.is_writing()) else {
            return self.unlock_input(app, keys);
        };
        let is_reading = matches!(&self.ask, Some(Ask::Install { counts, .. }) if counts.is_pending(app));
        // The press that opened it, repeated, confirms nothing.
        let is_guarded = is_reading || self.is_guarded();
        if !is_guarded
            && prompt.confirm.as_ref().is_some_and(|own| keys.is_pressed(own.key))
            && let Some(ask) = self.ask.take()
        {
            return self.confirm(app, ask);
        }
        if keys.is_pressed(prompt.cancel.key) {
            if is_guarded && self.ask.as_ref().is_some_and(cancel_acts) {
                return Flow::Stay;
            }
            match self.ask.take() {
                Some(Ask::BlockedThen { then, .. }) => self.open(*then),
                Some(Ask::Release(release)) => release.put_off(app),
                Some(Ask::SaveChanges(unsaved)) if unsaved.is_raised() => self.keep_editing(),
                Some(Ask::Restart(restart)) => restart.cancel(app),
                _ => {}
            }
            return Flow::Stay;
        }
        if !prompt.choice_buttons().is_empty() {
            return self.press_choice(app, keys, prompt.choice_buttons(), is_guarded);
        }
        let is_second = !is_guarded && prompt.second().is_some_and(|own| keys.is_pressed(own.key));
        if is_second && let Some(ask) = self.ask.take() {
            return self.alternate(app, ask);
        }
        if let Some((row, is_flipped)) = self.ticked(&prompt, keys) {
            self.ask_row = row;
            self.ask.iter_mut().filter(|_| is_flipped).for_each(|ask| ask.flip(row));
        }
        Flow::Stay
    }

    /// The tick row `keys` reach, and whether they flip it.
    pub(super) fn ticked(&self, prompt: &Prompt, keys: &Keys) -> Option<(usize, bool)> {
        let ticks = prompt.ticks();
        let open: Vec<usize> = (0..ticks.len()).filter(|i| ticks[*i].is_enabled).collect();
        let at = open.iter().position(|row| *row == self.ask_row).unwrap_or(0) as i32;
        let stepped = *open.get((at + keys.up_down).checked_rem_euclid(open.len() as i32)? as usize)?;
        let tapped = keys.row.filter(|row| open.contains(row));
        // With tick rows, A ticks as a tick key does.
        let is_tick = prompt.tick_key().is_some_and(|own| keys.is_pressed(own.key)) || keys.is_pressed(Key::A);
        Some((tapped.unwrap_or(stepped), tapped.is_some() || is_tick))
    }

    /// Keeps the open question's facts up to date.
    pub(super) fn check_ask(&mut self, app: &App) {
        let is_changed = match &mut self.ask {
            Some(Ask::Uninstall(sheet)) => {
                let before = sheet.ticks.len();
                let is_kept = sheet.keeps(app);
                let after = sheet.ticks.len();
                if is_kept {
                    self.ask_row = self.ask_row.min(after.saturating_sub(1));
                } else {
                    self.ask = None;
                }
                after != before
            }
            Some(Ask::Launch(launch)) => {
                let jobs = app.state.transfer_count();
                mem::replace(&mut launch.jobs, jobs) != jobs
            }
            Some(Ask::Install { counts, older, .. }) => {
                let before = counts.warnings(older.is_some());
                let is_changed = counts.refresh(app);
                if counts.warnings(older.is_some()) & !before != 0 {
                    self.guard();
                }
                is_changed
            }
            Some(Ask::Clash(clash)) => clash.weigh(),
            Some(Ask::Delete { weight, undone, unweighed, .. }) => {
                let found = unweighed.as_ref().and_then(Unweighed::found);
                if let Some(found) = found {
                    ((*weight, *undone), *unweighed) = (found, None);
                }
                found.is_some()
            }
            _ => false,
        };
        if is_changed {
            self.ask_changed();
        }
    }
}
