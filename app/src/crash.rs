//! What a crash said, kept for the next start.

use server::card::dirs;
use server::platform::Fs;
use server::state::Note;
use server::time;

use crate::app::App;
use crate::whole::FsExt;

/// Where a crash leaves its words until the next start.
fn left() -> String {
    format!("{}/crash.txt", dirs::LOGS)
}

/// Writes what the crash said, if the card takes it.
pub fn keep(sd: &dyn Fs, said: &str) {
    let text = format!("{} {}\n{said}\n", server::NAME, server::VERSION);
    sd.mkdirs(dirs::LOGS).and_then(|()| sd.write_all(&left(), text.as_bytes())).ok();
}

/// Names the last run's crash in the log, once.
pub fn tell(app: &App) {
    let left = left();
    if app.sd.stat(&left).is_err() {
        return;
    }
    let kept = format!("{}/crash-{}.txt", dirs::LOGS, time::file_stamp(time::now()));
    match app.sd.rename(&left, &kept) {
        Ok(()) => app.state.log(Note::crash_kept(&kept)),
        Err(error) => app.state.log(Note::move_item_failed(&left, &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Bench;

    fn log(bench: &Bench) -> Vec<String> {
        let locale = ui::Language::DEFAULT.locale();
        bench.app.state.with_log_since(0, |all| all.lines.map(|line| line.text(locale)).collect())
    }

    #[test]
    fn a_crash_is_named_at_the_next_start_and_only_then() {
        let bench = Bench::new("crash-kept", None);
        tell(&bench.app);
        assert!(!log(&bench).iter().any(|line| line.contains("crash")), "nothing crashed");
        keep(bench.app.sd.as_ref(), "panicked at app/src/run.rs:1:2:\nindex out of bounds");
        tell(&bench.app);
        let told: Vec<String> = log(&bench).into_iter().filter(|line| line.contains("/crash-")).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        let path = told[0].split(' ').next_back().unwrap();
        let text = String::from_utf8(bench.app.sd.read_all(path).unwrap()).unwrap();
        assert_eq!(
            text,
            format!("{} {}\npanicked at app/src/run.rs:1:2:\nindex out of bounds\n", server::NAME, server::VERSION)
        );
        tell(&bench.app);
        assert_eq!(log(&bench).iter().filter(|line| line.contains("/crash-")).count(), 1);
    }
}
