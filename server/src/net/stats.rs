//! One verbose log line per request that moved much.

use std::fmt::Write;
use std::time::Duration;

use crate::ctx::Runtime;
use crate::http::{Connection, Tally};
use crate::state::Note;

/// Requests that move this much get a line.
const LOGGED_BYTES: u64 = 256 * 1024;
/// A value the platform does not tell.
const UNKNOWN: &str = "?";
const BYTES_PER_MB: f64 = 1e6;

/// Megabytes per second; zero for no time.
fn mb_per_second(bytes: u64, time: Duration) -> f64 {
    let seconds = time.as_secs_f64();
    if seconds > 0.0 { bytes as f64 / BYTES_PER_MB / seconds } else { 0.0 }
}

/// Average bytes of the calls that moved some.
fn average(calls: u32, waits: u32, bytes: u64) -> u64 {
    bytes.checked_div(u64::from(calls.saturating_sub(waits))).unwrap_or(0)
}

/// The figures as `key=value` words, for scripts.
fn words(context: &Runtime, connection: &Connection, tally: &Tally, worker: u32) -> String {
    let Tally { reads, read_waits, read_bytes, largest_read, .. } = *tally;
    let Tally { writes, write_waits, written_bytes, largest_write, .. } = *tally;
    let (moved, time) = (read_bytes.max(written_bytes), connection.began.elapsed());
    let (receive, send) = context.system.socket_buffers().unwrap_or_default();
    let place = context.system.placement().map(|at| (at.core.to_string(), format!("0x{:X}", at.priority)));
    let (core, priority) = place.unwrap_or_else(|| (UNKNOWN.into(), UNKNOWN.into()));
    let mut text = format!("bytes={moved} ms={} mb_s={:.2}", time.as_millis(), mb_per_second(moved, time));
    let read_average = average(reads, read_waits, read_bytes);
    let write_average = average(writes, write_waits, written_bytes);
    write!(text, " reads={reads} read_avg={read_average} read_max={largest_read} read_waits={read_waits}")
        .unwrap_or_default();
    write!(text, " writes={writes} write_avg={write_average} write_max={largest_write} write_waits={write_waits}")
        .unwrap_or_default();
    write!(
        text,
        " {} rcvbuf={receive} sndbuf={send} worker={worker} core={core} priority={priority}",
        context.system.io()
    )
    .unwrap_or_default();
    write!(
        text,
        " mhz={} wifi_start={} wifi_end={}",
        context.system.clock_mhz(),
        connection.wifi_bars,
        context.system.wifi_bars()
    )
    .unwrap_or_default();
    let (longest, lost) = (tally.longest_lull.as_millis(), tally.lull_time.as_millis());
    write!(text, " lulls={} lull_max={longest} lull_ms={lost} {}", tally.lulls, context.system.radio())
        .unwrap_or_default();
    text
}

/// Logs `connection`'s last request while verbose lines are wanted.
pub(super) fn note(context: &Runtime, connection: &mut Connection, worker: u32) {
    let tally = std::mem::take(&mut connection.tally);
    if tally.read_bytes.max(tally.written_bytes) < LOGGED_BYTES || !context.state.wants_verbose() {
        return;
    }
    let note = if tally.read_bytes >= tally.written_bytes { Note::transfer_stats_in } else { Note::transfer_stats_out };
    context.state.log(note(&connection.label, &words(context, connection, &tally, worker)));
}
