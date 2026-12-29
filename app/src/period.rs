//! Every period and pause of the console program, by state.

use std::time::{Duration, Instant};

pub use server::period::{COVER_PRIME_WAIT, RETRY_PAUSE, SAMPLES_STALE};

// Lit screens.

/// Ten frames a second: progress and arrows move smoothly.
pub const FRAME: Duration = Duration::from_millis(100);
/// A finger resting this long on a key repeats it.
pub const KEY_HOLD_AFTER: Duration = Duration::from_millis(500);
/// A repeating touched key types again this often.
pub const KEY_HOLD_EVERY: Duration = Duration::from_millis(100);
/// Frames before a held key repeats: half a second.
pub const KEY_REPEAT_DELAY: u32 = 30;
/// Frames between repeats: ten steps a second.
pub const KEY_REPEAT_INTERVAL: u32 = 6;
/// A page's held key repeats as the console's, after this.
pub const PAGE_REPEAT_DELAY: Duration = Duration::from_millis(500);
/// Then ten steps a second.
pub const PAGE_REPEAT_INTERVAL: Duration = Duration::from_millis(100);
/// A button held this long lets go without acting.
pub const PRESS_LIMIT: Duration = Duration::from_secs(1);
/// A held key scrolls at reading pace for a second.
pub const SCROLL_RAMP_AFTER: Duration = Duration::from_secs(1);
/// Then the pace rises over two seconds to its fastest.
pub const SCROLL_RAMP: Duration = Duration::from_secs(2);
/// Smooth scrolling steps once a vertical blank, sixty a second.
pub const SCROLL_FRAME: Duration = Duration::from_micros(16_667);
/// A slow frame moves at most this far; nothing jumps.
pub const SCROLL_STEP_MOST: Duration = Duration::from_millis(50);
/// A confirm this soon after opening was meant before it.
pub const CONFIRM_GUARD: Duration = Duration::from_millis(400);
/// Ended work is watched this long for the next job.
pub const LED_SETTLE: Duration = Duration::from_secs(2);
/// A plain note shows two seconds, long enough to read.
pub const NOTE_SHOWN: Duration = Duration::from_secs(2);
/// Filter rows slide into place over a fifth second.
pub const SLIDE: Duration = Duration::from_millis(200);
/// Each step of it waits two vertical blanks.
pub const SLIDE_STEP: Duration = Duration::from_micros(33_333);
/// Ended work holds the active drawer open for bursts.
pub const ACTIVE_HOLD: Duration = Duration::from_millis(300);
/// Tabs slide over twelve vertical blanks, about a fifth second.
pub const TAB_SLIDE_FRAMES: u32 = 12;
/// A resting cursor is read; rows passed over are not.
pub const CURSOR_REST: Duration = Duration::from_millis(300);
/// A device is active five seconds after its last request.
pub const DEVICE_ACTIVE: Duration = Duration::from_secs(5);
/// A quarter second of bytes gives a steady transfer speed.
pub const RATE_STEP: Duration = Duration::from_millis(250);
/// Speeds follow new readings over about two seconds.
pub const RATE_SMOOTHING: Duration = Duration::from_secs(2);
/// One sample a second for a minute of graph.
pub const HISTORY_SAMPLES: usize = 60;
/// Seconds of that graph apart; presses add no samples.
pub const SPEED_APART: Duration = Duration::from_millis(900);
/// Monitor samples closer than half a second are skipped.
pub const SAMPLE_APART: Duration = Duration::from_millis(500);
/// Half a second of silent frames shows a sensor unknown.
pub const MOTION_SILENT_FRAMES: u32 = 30;
/// Live diagnostics are read twice a second while shown.
pub const DIAG_REFRESH: Duration = Duration::from_millis(500);
/// The clocks page shows seconds, so it reads every second.
pub const CLOCKS_REFRESH: Duration = Duration::from_secs(1);

// Load samplers, while the Monitor shows.

/// A tenth of each quarter second spins, measuring a core.
pub const LOAD_WINDOW: Duration = Duration::from_millis(25);
pub const LOAD_REST: Duration = Duration::from_millis(225);
/// Longer than a loop pass, shorter than a time slice.
pub const LOAD_GAP: Duration = Duration::from_micros(200);
/// Samplers end once unread this long: the Monitor closed.
pub const LOAD_WATCHED: Duration = Duration::from_millis(2500);

// The camera, while the scan screen is open.

/// A stop waits this long for the camera's end.
pub const CAMERA_STOP_WAIT: Duration = Duration::from_secs(1);
/// HOME and closing wait this long for a changing service.
pub const CHANGE_WAIT: Duration = Duration::from_secs(1);
/// The camera's last transfer is looked for every millisecond.
pub const CAMERA_BUSY_PAUSE: Duration = Duration::from_millis(1);
/// Reads give way to newer pictures after this long.
pub const SCAN_PATIENCE: Duration = Duration::from_millis(250);
/// A read code shows outlined this long before going on.
pub const SCAN_FOUND_SHOWN: Duration = Duration::from_millis(400);
/// No new picture for this long fails the camera.
pub const SCAN_PICTURE_WAIT: Duration = Duration::from_secs(3);

// Dark screens and the lid.

/// Dark and idle, twenty passes a second answer a key.
pub const DARK_STEP: Duration = Duration::from_millis(50);
/// Listening under a closed lid polls forty times a second.
pub const LID_LISTEN_STEP: Duration = Duration::from_millis(25);
/// Shoulder presses this close together count as a chord.
pub const LID_CHORD_WINDOW: Duration = Duration::from_millis(90);
/// Paused pocket playback waits this long before sleep.
pub const POCKET_PAUSE_GRACE: Duration = Duration::from_mins(3);
/// Without its wanted server, a closed lid sleeps after this.
pub const SERVING_GRACE: Duration = Duration::from_mins(10);
/// A closed lid is noticed within a quarter second.
pub const LID_EVERY: Duration = Duration::from_millis(250);
/// A console service this late holds up no other.
pub const SERVICE_PATIENCE: Duration = Duration::from_millis(250);
/// An order waits two frames at most for another call.
pub const ORDER_PATIENCE: Duration = Duration::from_millis(34);
/// Without a pass this long, nobody reads the answers.
pub const UNWATCHED: Duration = Duration::from_millis(500);
/// Screens going dark fade over thirty blanks, half a second.
pub const DARK_FADE_FRAMES: u32 = 30;
/// Bounded wait for cleared sound waves to retire.
pub const SOUND_CLEAR_WAIT: Duration = Duration::from_millis(100);
/// Poll interval while waiting for cleared sound waves.
pub const SOUND_CLEAR_POLL: Duration = Duration::from_millis(1);
/// Brief mute window before clearing or pausing sound.
pub const SOUND_RAMP_PAUSE: Duration = Duration::from_millis(5);
/// Gain ramp step duration when unpausing hardware audio.
pub const SOUND_RAMP_STEP: Duration = Duration::from_millis(2);

// Polls and retries.

/// A QR code link is renewed below this.
pub const QR_LINK_LEFT_LEAST: Duration = Duration::from_secs(10);
/// Wi-Fi, the card and the server, once a second.
pub const POLL: Duration = Duration::from_secs(1);
/// Wi-Fi is asked again after 30 s, doubling to 600.
pub const CONNECT_AGAIN: Duration = Duration::from_secs(30);
pub const CONNECT_MOST: Duration = Duration::from_secs(600);
/// The tables' checks wait this long for KGB's answer.
pub const ANSWER_WAIT: Duration = Duration::from_secs(5);
/// After every port failed, the server tries again soon.
pub const SERVER_START_AGAIN: Duration = Duration::from_secs(5);
/// A stopped server lets its sockets close for a second.
pub const SERVER_RESTART_PAUSE: Duration = Duration::from_secs(1);
/// Idle pause before dirty song metadata flushes off-thread.
pub const MUSIC_CACHE_IDLE_FLUSH: Duration = Duration::from_secs(5);
/// Grace wait while sound starts before leaving Playing.
pub const MUSIC_PLAY_WAIT: Duration = Duration::from_secs(2);
/// Time cap of a job counting unseen or during playback.
pub const LONG_COUNT_BUDGET: Duration = Duration::from_secs(1);

// Leaving.

/// Exiting fades the screens over eighteen blanks, about 300 ms.
pub const EXIT_FADE_FRAMES: u32 = 18;
/// A launch, reboot or power-off shows its note briefly first.
pub const LEAVE_PAUSE: Duration = Duration::from_millis(300);
/// The countdown before a restart or power-off, with Cancel.
pub const COUNTDOWN: Duration = Duration::from_secs(10);
/// The reloading note shows before an updated app restarts.
pub const UPDATE_RESTART_PAUSE: Duration = Duration::from_millis(2500);
/// A restart leaves once the screens stayed lit this long.
pub const RESTART_SETTLE: Duration = Duration::from_secs(2);
/// The backlight is asked for again after it came on.
pub const LIGHT_AGAIN: Duration = Duration::from_millis(1500);
/// A press asks for the backlight again this often.
pub const LIGHT_BY_PRESS_EVERY: Duration = Duration::from_secs(10);
/// Behind HOME for longer, the console may have slept.
pub const HOME_PEEK: Duration = Duration::from_secs(3);
/// The same for the system keyboard, where typing takes time.
pub const TYPING: Duration = Duration::from_secs(30);
/// A press proves the lid open for this long.
pub const LID_PROVED_OPEN: Duration = Duration::from_secs(30);
/// The socket service may still let the last app go.
pub const SOCKETS_OPEN_PAUSE: Duration = Duration::from_millis(200);
/// The console gets five seconds to act on a jump.
pub const JUMP_WAIT: Duration = Duration::from_secs(5);
/// A panic rests this long while another one is written.
pub const PANIC_REST: Duration = Duration::from_millis(5);
/// An install waits this long for the main thread.
pub const HOME_PATIENCE: Duration = Duration::from_secs(5);
/// Closing waits five seconds for playlists, transfers and the server.
pub const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// Closing unseen looks fifty times a second.
pub const CLOSE_STEP: Duration = Duration::from_millis(20);

/// Next poll after one ends at `after`, aligned to `started`.
pub fn next_poll(started: Instant, after: Instant) -> Instant {
    let polls = after.saturating_duration_since(started).as_secs() / POLL.as_secs() + 1;
    let aligned = started + Duration::from_secs(polls.saturating_mul(POLL.as_secs()));
    if aligned.saturating_duration_since(after) < POLL / 2 { aligned + POLL } else { aligned }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_poll_aligns_to_uptime_second_when_fast_and_never_chains_after_slow_work() {
        let started = Instant::now();
        // Fast poll right after the first uptime second.
        let fast = started + Duration::from_millis(1005);
        assert_eq!(next_poll(started, fast), started + Duration::from_secs(2));
        // Poll during dark or closed-lid cadence stays aligned.
        let dark = started + Duration::from_millis(1252);
        assert_eq!(next_poll(started, dark), started + Duration::from_secs(2));
        // Slow poll taking over a second advances past completion.
        let slow = started + Duration::from_millis(2205);
        assert_eq!(next_poll(started, slow), started + Duration::from_secs(3));
        // Slow poll ending right before a boundary leaves breathing room.
        let edge = started + Duration::from_millis(2995);
        let scheduled = next_poll(started, edge);
        assert_eq!(scheduled, started + Duration::from_secs(4));
        assert!(scheduled.duration_since(edge) >= POLL / 2);
    }
}
