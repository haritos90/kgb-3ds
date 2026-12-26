//! Every period, pause and window of the server, by state.

use std::time::Duration;

// Serving.

/// A burst of requests keeps its workers; idle ones end.
pub const WORKER_REST: Duration = Duration::from_secs(30);
/// Devices that left are dropped after two minutes of silence.
pub const DEVICE_QUIET: Duration = Duration::from_secs(120);
/// Bonjour probes: a quarter second apart, as RFC 6762 asks.
pub const PROBE_GAP: Duration = Duration::from_millis(250);
/// Announced at 0, 1 and 3 s: RFC 6762 doubling.
pub const ANNOUNCE_AT: [Duration; 3] = [Duration::ZERO, Duration::from_secs(1), Duration::from_secs(3)];
/// One name question a second keeps the multicast quiet.
pub const NAME_QUESTION_GAP: Duration = Duration::from_secs(1);
/// Bonjour's replies are counted by the second.
pub const REPLY_WINDOW: Duration = Duration::from_secs(1);
/// Bonjour's socket wait never spins at zero.
pub const MDNS_LEAST_WAIT: Duration = Duration::from_millis(1);

// Signing in.

/// Both PINs turn every half minute.
pub const PIN_TURN: Duration = Duration::from_secs(30);
/// Wrong PINs lock an address 2 s, doubling each time.
pub const PIN_FIRST_LOCK: Duration = Duration::from_secs(2);
/// Five minutes at most: a mistyped PIN never locks long.
pub const PIN_LONGEST_LOCK: Duration = Duration::from_mins(5);
/// Every address waits a second once many PINs failed.
pub const PIN_FIRST_PAUSE: Duration = Duration::from_secs(1);
/// Five minutes at most for all addresses together.
pub const PIN_LONGEST_PAUSE: Duration = Duration::from_mins(5);
/// One wrong PIN forgiven per five minutes: resting never pays.
pub const PIN_FAILURE_FADE: Duration = PIN_LONGEST_LOCK;
/// A ticket signs in once, for three minutes unless set.
pub const LINK_TICKET_LIFE: Duration = Duration::from_mins(3);
/// A NAND session ends after a quarter hour unused.
pub const NAND_SESSION_IDLE: Duration = Duration::from_mins(15);
/// Keys pressed on the console open NAND changes this long.
pub const NAND_UNLOCK: Duration = Duration::from_mins(30);
/// Clocks half a minute apart: one missed a sleep.
pub const CLOCKS_APART: Duration = Duration::from_secs(30);

// Jobs.

/// Half a second of transfer gives a speed worth logging.
pub const RATED_AFTER: Duration = Duration::from_millis(500);
/// No progress for ten seconds reads as stalled.
pub const ETA_STALL_AFTER: Duration = Duration::from_secs(10);
/// A job's speed is measured in blocks of five seconds.
pub const ETA_BLOCK: Duration = Duration::from_secs(5);
/// The speed of the last minute tells the time left.
pub const ETA_MEMORY: Duration = Duration::from_secs(60);
/// Another speed counts once it has lasted ten seconds.
pub const ETA_TURN_AFTER: Duration = Duration::from_secs(10);
/// The shown time leans toward the estimate over twenty seconds.
pub const ETA_SETTLE: Duration = Duration::from_secs(20);
/// Deletes slower than a second are offered in the background.
pub const LONG_DELETE: Duration = Duration::from_secs(1);
/// A paused install waits two minutes for its upload's return.
pub const PARKED_INSTALL_GRACE: Duration = Duration::from_secs(120);
/// A paused upload waits as long for its resume.
pub const HELD_UPLOAD_GRACE: Duration = PARKED_INSTALL_GRACE;
/// Twice a second notices soon that a parked install ended.
pub const PARKED_INSTALL_POLL: Duration = Duration::from_millis(500);
/// A waiting script sees a cancel in half a second.
pub const ANSWER_POLL: Duration = PARKED_INSTALL_POLL;
/// A new upload waits five seconds for a stalled one.
pub const UPLOAD_TAKEOVER_TIMEOUT: Duration = Duration::from_secs(5);
/// The stalled upload is looked at twenty times a second.
pub const UPLOAD_TAKEOVER_POLL: Duration = Duration::from_millis(50);
/// An install or removal waits this long for its refresh.
pub const REFRESH_LIMIT: Duration = Duration::from_secs(30);
/// The refresh is looked at ten times a second.
pub const REFRESH_POLL: Duration = Duration::from_millis(100);
/// A changed Done list is written after three still seconds.
pub const DONE_LIST_STILL: Duration = Duration::from_secs(3);
/// Three seconds bridge a folder copy's gaps between two requests.
pub const WRITE_GAP: Duration = Duration::from_secs(3);
/// Work refused under the system keyboard may ask again then.
pub const KEYBOARD_RETRY: Duration = Duration::from_secs(15);
/// Twenty seconds measures a download's speed well enough.
pub const INTERNET_TEST_TIME: Duration = Duration::from_secs(20);
/// A link's first pause before it asks again; each doubles.
pub const RECONNECT_PAUSE: Duration = Duration::from_secs(2);
/// A link's longest pause between two asks.
pub const RECONNECT_LONGEST_PAUSE: Duration = Duration::from_secs(16);

// Folders.

/// Work that found no free thread tries again later.
pub const RETRY_PAUSE: Duration = Duration::from_secs(2);
/// A listing slower than this shows its progress.
pub const SLOW_LISTING: Duration = Duration::from_millis(300);
/// Between looks at whether a job still writes.
pub const WRITE_WAIT: Duration = Duration::from_millis(50);
/// Time cap per progressive metadata or tree micro-batch.
pub const ENRICH_BATCH_BUDGET: Duration = Duration::from_millis(150);

// Update checks.

/// Checks wait, so Wi-Fi and the server settle first.
pub const UPDATE_CHECK_SETTLE: Duration = Duration::from_secs(10);
/// An app counts as new in the store this long.
pub const NEWS_KEPT: Duration = Duration::from_hours(30 * 24);

// Screens.

/// Screens off after one, five or fifteen idle minutes.
pub const SCREENS_OFF_AFTER: [Duration; 3] = [Duration::from_mins(1), Duration::from_mins(5), Duration::from_mins(15)];
/// The touch delay counts in hundredths of a second.
pub const TOUCH_DELAY_STEP: Duration = Duration::from_millis(10);
/// Info and success toasts: long enough to read a line.
pub const TOAST_SHORT: Duration = Duration::from_millis(1500);
/// Warnings stay half a second longer.
pub const TOAST_WARNING: Duration = Duration::from_secs(2);
/// Errors stay longest, so their cause can be read.
pub const TOAST_ERROR: Duration = Duration::from_millis(2500);
/// A second press while saving shows "still saving" this long.
pub const SCREENSHOT_BUSY_SHOWN: Duration = Duration::from_millis(500);
/// Saves quicker than half a second show no saving note.
pub const SLOW_SCREENSHOT: Duration = Duration::from_millis(500);

// Watching pages.

/// Ten pictures a second, as fast as the app draws.
pub const PICTURE_PACE: Duration = Duration::from_millis(100);
/// Two a second while a transfer runs, which matters more.
pub const BUSY_PICTURE_PACE: Duration = Duration::from_millis(500);
/// A page's question waits two seconds, then hears nothing new.
pub const PICTURE_WAIT: Duration = Duration::from_secs(2);
/// An answer not sent in five seconds is dropped.
pub const PICTURE_SEND: Duration = Duration::from_secs(5);
/// A page silent ten seconds has left.
pub const WATCHER_SILENCE: Duration = Duration::from_secs(10);
/// Pictures' memory goes once no page asked that long.
pub const PICTURES_KEPT: Duration = WATCHER_SILENCE;
/// Bytes sent while a transfer runs are averaged over this.
pub const PICTURE_BUDGET_WINDOW: Duration = Duration::from_secs(2);
/// A page unheard for a second lets go of everything.
pub const PRESS_SILENCE: Duration = Duration::from_secs(1);
/// A batch of presses replays over a second at most.
pub const REPLAY_MOST: Duration = Duration::from_secs(1);
/// A Store query goes when no page asked that long.
pub const STORE_QUERY_KEPT: Duration = Duration::from_mins(1);

// Readings.

/// A gap past 2.5 s starts a series again.
pub const SAMPLES_STALE: Duration = Duration::from_millis(2500);
/// Too few drops in half an hour: a slow drain.
pub const USE_RATE_UNDER_AFTER: Duration = Duration::from_mins(30);

// Music.

/// Blocks last 140 ms; this refills them in time.
pub const MUSIC_STEP: Duration = Duration::from_millis(50);
/// The sound thread's time to end as the app closes.
pub const MUSIC_QUIT_WAIT: Duration = Duration::from_millis(500);
/// Brief yield so audio opens before cover reads start.
pub const COVER_PRIME_WAIT: Duration = Duration::from_millis(150);
/// Brief pause between cold library probes while audio plays.
pub const LIBRARY_AUDIO_YIELD: Duration = Duration::from_millis(4);
/// Rest before each folder counted during playback.
pub const COUNT_REST: Duration = Duration::from_millis(50);
/// Pace between library discovery progress notifications.
pub const LIBRARY_DISCOVER_PACE: Duration = Duration::from_millis(200);
/// Pace between progressive library index snapshots.
pub const LIBRARY_PROGRESS_PACE: Duration = Duration::from_millis(250);
/// Periodic playback checkpoint interval while music plays.
pub const MUSIC_RESUME_SAVE: Duration = Duration::from_secs(30);
