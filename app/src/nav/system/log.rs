//! The Log page of the System tab.

use server::card::dirs;
use server::failure::Failure;
use server::platform::Worker;
use server::state::Note;
use server::state::SAVED_HEADER;
use server::time::{self, TimeFormat};
use server::toast::Toast;
use ui::Label;
use ui::model::controls::log;
use ui::model::{Bottom, Key, List, LogLines, LogPage, Top};
use ui::screens::{LOG_ROWS, LOG_WINDOW};

use super::log_reader::LogReader;
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::reader::{self, Outcome};
use crate::nav::{Control, Effect, Frame, Keys};
use crate::view::log_line;
use crate::whole::FsExt;

pub(super) const CONTROLS: [Control; 4] = [
    Control::named(&[Key::Up, Key::Down], Label::ControlScroll),
    Control::named(&[Key::Left, Key::Right], Label::ControlPage),
    Control::bound(&log::SAVE),
    Control::named(&[Key::B], Label::ControlBack),
];

impl State {
    /// Whether the log shows in the reader.
    pub fn is_in_reader(&self) -> bool {
        self.page == Page::Log && self.log_reader.is_some()
    }

    /// Whether the open log reader holds a console-only line.
    pub fn hides_log_reader(&self) -> bool {
        self.page == Page::Log && self.log_reader.as_ref().is_some_and(LogReader::has_console_only)
    }

    pub(super) fn log_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if let Some(column) = &mut self.log_reader {
            return match column.input(&frame.app.state, keys) {
                Outcome::Closed => {
                    self.close_reader(frame.app);
                    Effect::None
                }
                Outcome::Resized(size) => {
                    reader::keep(frame.app, size);
                    Effect::None
                }
                Outcome::Moved => Effect::None,
                Outcome::Still => Effect::Still,
            };
        }
        let mut effect = Effect::None;
        if keys.is_pressed(Key::B) {
            self.page = Page::Menu;
        } else if keys.is_pressed(log::SAVE.key) {
            effect = self.save_log(frame);
        } else if keys.is_pressed(log::READER.key) {
            self.open_reader(frame);
            return effect;
        }
        let by = (keys.up_down + keys.side * LOG_ROWS as i32) * LOG_WINDOW.pitch;
        if by != 0 || keys.scroll.is_some() {
            let total = frame.app.state.log_len();
            let end = LOG_WINDOW.end(total);
            let moved = LOG_WINDOW.clamp(keys.scroll.unwrap_or(self.log_at(total)) + by, total);
            // At the end the view follows new lines again.
            self.log_offset = (moved < end).then_some(moved);
        }
        effect
    }

    /// Opens the reader at the page's top line.
    fn open_reader(&mut self, frame: &Frame) {
        let total = frame.app.state.log_len();
        let from_end = self.log_offset.map(|_| total - LOG_WINDOW.first(self.log_at(total)).min(total));
        let opening = (frame.settings.system_log_level(), reader::size(&frame.settings));
        self.log_reader = Some(LogReader::open(&frame.app.state, opening, from_end));
    }

    /// Back to the page at the line read, or following.
    pub(super) fn close_reader(&mut self, app: &App) {
        let Some(column) = self.log_reader.take() else { return };
        let total = app.state.log_len();
        self.log_offset = column.first_from_end().map(|back| {
            let first = total.saturating_sub(back) as i32 * LOG_WINDOW.pitch;
            LOG_WINDOW.clamp(first, total)
        });
    }

    /// The scroll of a log of `total` lines, in pixels.
    fn log_at(&self, total: usize) -> i32 {
        let end = LOG_WINDOW.end(total);
        self.log_offset.map_or(end, |offset| offset.min(end))
    }

    /// Picks up a finished log save; true when saved.
    pub fn take_log_saved(&mut self) -> bool {
        let Some(saved) = self.log_saving.take() else { return false };
        if let Some(name) = saved {
            self.log_file = Some(name);
            return true;
        }
        false
    }

    /// Saves the log to the card off the screen thread.
    fn save_log(&mut self, frame: &Frame) -> Effect {
        if !self.log_saving.is_free() {
            return Effect::None;
        }
        let now = time::now();
        let date = language::date(now, frame.settings.date);
        let clock = language::clock(now, TimeFormat::TwentyFourHourSeconds);
        let name = format!("log-{}.txt", time::file_stamp(now));
        let path = format!("{}/{name}", dirs::LOGS);
        let header = format!(
            "{} {}\n{} {}\n{date} {clock}\n\n{SAVED_HEADER}\n",
            server::NAME,
            server::VERSION,
            frame.status.model,
            frame.status.firmware
        );
        let (locale, date_format) = (language::locale(), frame.settings.date);
        let (sd, state, refusals) = (frame.app.sd.clone(), frame.app.state.clone(), frame.app.refusals.clone());
        let job = move || {
            let mut text = header;
            // Every public line ends with a newline, the last too.
            state.with_log_since(0, |all| {
                for line in all.public() {
                    text.push_str(&line.saved(locale, date_format));
                    text.push('\n');
                }
            });
            match sd.mkdirs(dirs::LOGS).and_then(|()| sd.write_all(&path, text.as_bytes())) {
                Ok(()) => {
                    state.log(Note::log_saved(&path));
                    Some(name)
                }
                Err(error) => {
                    state.log(Note::log_not_saved(&error));
                    refusals.because(Toast::NotSaved, Failure::of_io(&error));
                    None
                }
            }
        };
        if !self.log_saving.start_as(frame.app, Worker::Keep, job) {
            frame.app.state.log(Note::log_not_saved(Failure::NoThread));
            frame.app.refusals.because(Toast::NotSaved, Failure::NoThread);
            return Effect::None;
        }
        if self.take_log_saved() { Effect::FilesChanged } else { Effect::None }
    }

    pub(super) fn log_top(&self, frame: &Frame) -> Top {
        if let Some(column) = &self.log_reader {
            return Top::Reader(column.views().0);
        }
        let at = self.log_at(frame.app.state.log_len());
        let (first, shift) = (LOG_WINDOW.first(at), LOG_WINDOW.shift(at));
        frame.app.state.with_log_page(Some(first), LOG_ROWS + usize::from(shift > 0), |page| {
            let (first, total) = (page.first, page.total);
            let lines = List { rows: page.lines.map(log_line).collect(), cursor: None, first, total };
            Top::Log(LogLines { lines, shift })
        })
    }

    pub(super) fn log_bottom(&self, frame: &Frame) -> Bottom {
        if let Some(column) = &self.log_reader {
            return Bottom::Reader(column.views().1);
        }
        let saved = self.log_file.clone().unwrap_or_else(|| language::UNKNOWN.into());
        let at = self.log_at(frame.app.state.log_len());
        let (first, shift) = (LOG_WINDOW.first(at), LOG_WINDOW.shift(at));
        frame.app.state.with_log_page(Some(first), LOG_ROWS, |page| {
            let (first, shown, total) = (page.first, page.lines.len(), page.total);
            Bottom::Log(LogPage { first, shown, total, shift, saved })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use server::card::dirs;
    use server::lock::LockExt;
    use server::state::Note;
    use server::toast::Toast;
    use ui::model::controls::log;
    use ui::model::{Bottom, Key, Tab, Touch};

    use crate::language;
    use crate::nav::tests::on;
    use crate::tests::{Bench, ReadOnly, answered};
    use crate::whole::FsExt;

    fn open_log(bench: &mut Bench) {
        // Updates, Settings, then Log.
        bench.press(Key::Down);
        bench.press(Key::Down);
        bench.press(Key::A);
    }

    fn saved_label(bench: &mut Bench) -> String {
        let (_, bottom) = bench.screens();
        let Bottom::Log(page) = bottom.body else { panic!("not Log") };
        page.saved
    }

    #[test]
    fn save_log_runs_off_thread_with_lanes_apart() {
        let mut bench = on("log-save-apart", Tab::System);
        bench.app.state.log(Note::autostart_off());
        open_log(&mut bench);
        assert_eq!(saved_label(&mut bench), language::UNKNOWN);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let held = bench.fake.lane_pause.clone();
        let pause = held.locked();
        let began = Instant::now();
        bench.press(log::SAVE.key);
        assert!(began.elapsed() < Duration::from_millis(50), "save_log waited {:?}", began.elapsed());
        assert!(bench.nav.system.is_moving());
        assert!(bench.app.sd.stat(dirs::LOGS).is_err(), "write ran on main thread");
        assert_eq!(saved_label(&mut bench), language::UNKNOWN);
        drop(pause);
        let deadline = Instant::now() + Duration::from_secs(5);
        let name = loop {
            let shown = saved_label(&mut bench);
            if shown != language::UNKNOWN {
                break shown;
            }
            assert!(Instant::now() < deadline, "log save never finished");
            std::thread::sleep(Duration::from_millis(5));
        };
        let is_txt = std::path::Path::new(&name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("txt"));
        assert!(name.starts_with("log-") && is_txt, "{name}");
        let path = format!("{}/{name}", dirs::LOGS);
        let written = String::from_utf8(bench.app.sd.read_all(&path).unwrap()).unwrap();
        assert!(written.contains(server::NAME), "{written}");
        assert!(bench.logged().contains(&path), "{}", bench.logged());
    }

    #[test]
    fn save_log_reports_no_thread_and_card_errors() {
        let mut bench = on("log-save-full", Tab::System);
        open_log(&mut bench);
        bench.fake.is_full.store(true, Ordering::Relaxed);
        bench.press(log::SAVE.key);
        let raised = bench.app.refusals.take_toast().expect("a failure toast");
        assert_eq!(raised.toast, Toast::NotSaved);
        assert!(bench.logged().contains("SAVE log:"), "{}", bench.logged());

        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit/log-save-ro");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        let sd = server::host::HostFs::new(&root).unwrap();
        sd.mkdirs(dirs::APP).unwrap();
        answered().save(&sd, server::time::Formats::default()).unwrap();
        let mut bench = Bench::on(Arc::new(ReadOnly(sd)));
        bench.tap(Touch::Tab(Tab::System));
        open_log(&mut bench);
        bench.press(log::SAVE.key);
        let raised = bench.app.refusals.take_toast().expect("a failure toast");
        assert_eq!(raised.toast, Toast::NotSaved);
        assert!(bench.logged().contains("SAVE log:"), "{}", bench.logged());
    }

    fn file_names(bench: &mut Bench) -> Vec<String> {
        let (top, _) = bench.screens();
        let ui::model::Top::Files(files) = top.body else { panic!("not Files") };
        files.rows.rows.into_iter().map(|row| row.name).collect()
    }

    fn wait_file(bench: &mut Bench, wanted: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(name) = file_names(bench).into_iter().find(|name| wanted(name)) {
                return name;
            }
            assert!(Instant::now() < deadline, "saved log never appeared in Files");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn save_log_reloads_files_after_tab_switch_and_while_on_log() {
        let mut bench = on("log-save-reload-switch", Tab::Files);
        bench.app.sd.mkdirs(dirs::LOGS).unwrap();
        bench.nav.files.show(&format!("{}/any", dirs::LOGS));
        assert!(file_names(&mut bench).is_empty());
        bench.tap(Touch::Tab(Tab::System));
        open_log(&mut bench);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let pause = bench.fake.lane_pause.clone();
        let held = pause.locked();
        bench.press(log::SAVE.key);
        bench.tap(Touch::Tab(Tab::Files));
        assert!(file_names(&mut bench).is_empty());
        drop(held);
        let found = wait_file(&mut bench, |name| name.starts_with("log-"));
        bench.tap(Touch::Tab(Tab::System));
        assert_eq!(saved_label(&mut bench), found);

        let mut bench = on("log-save-reload-stay", Tab::Files);
        bench.app.sd.mkdirs(dirs::LOGS).unwrap();
        bench.nav.files.show(&format!("{}/any", dirs::LOGS));
        assert!(file_names(&mut bench).is_empty());
        bench.tap(Touch::Tab(Tab::System));
        open_log(&mut bench);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let pause = bench.fake.lane_pause.clone();
        let held = pause.locked();
        bench.press(log::SAVE.key);
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(5);
        let saved = loop {
            let shown = saved_label(&mut bench);
            if shown != language::UNKNOWN {
                break shown;
            }
            assert!(Instant::now() < deadline, "log save never finished");
            std::thread::sleep(Duration::from_millis(5));
        };
        bench.tap(Touch::Tab(Tab::Files));
        assert_eq!(wait_file(&mut bench, |name| name == saved), saved);
    }

    #[test]
    fn console_log_shows_nand_pin_while_saved_log_file_omits_it() {
        let mut bench = on("log-save-console-only", Tab::System);
        bench.app.state.log(Note::nand_access_on());
        bench.app.state.log(Note::nand_pin("246 810"));
        open_log(&mut bench);
        let (top, _) = bench.screens();
        let ui::model::Top::Log(view) = top.body else { panic!("not Log") };
        let shown: Vec<(String, bool)> =
            view.lines.rows.iter().map(|row| (row.text(language::current()), row.is_console_only)).collect();
        assert!(shown.contains(&("Info: NAND PIN: 246 810".into(), true)), "{shown:?}");
        bench.press(log::SAVE.key);
        let name = saved_label(&mut bench);
        assert_ne!(name, language::UNKNOWN);
        let written = String::from_utf8(bench.app.sd.read_all(&format!("{}/{name}", dirs::LOGS)).unwrap()).unwrap();
        assert!(written.contains("NAND access enabled"), "{written}");
        assert!(
            !written.contains("246 810") && !written.contains("246810") && !written.contains("nand_pin"),
            "{written}"
        );
    }
}
