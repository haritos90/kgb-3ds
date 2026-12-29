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

/// Hundredths of a megabyte per second; zero for no time.
fn speed(bytes: u64, time: Duration) -> u64 {
    // A byte a microsecond is a megabyte a second.
    let micros = time.as_micros() as u64;
    (bytes * 100 + micros / 2).checked_div(micros).unwrap_or(0)
}

/// Average bytes of the calls that moved some.
fn average(calls: u32, waits: u32, bytes: u64) -> u64 {
    bytes.checked_div(u64::from(calls.saturating_sub(waits))).unwrap_or(0)
}

fn millis_u64(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The figures as `key=value` words, for scripts.
fn words(context: &Runtime, connection: &Connection, tally: &Tally, worker: u32) -> String {
    let Tally { reads, read_waits, read_bytes, largest_read, .. } = *tally;
    let Tally { writes, write_waits, written_bytes, largest_write, .. } = *tally;
    let (moved, time) = (read_bytes.max(written_bytes), connection.began.elapsed());
    let (receive, send) = context.system.socket_buffers().unwrap_or_default();
    let place = context.system.placement().map(|at| (at.core.to_string(), format!("0x{:X}", at.priority)));
    let (core, priority) = place.unwrap_or_else(|| (UNKNOWN.into(), UNKNOWN.into()));
    let speed = speed(moved, time);
    let mut text = format!("bytes={moved} ms={} mb_s={}.{:02}", millis_u64(time), speed / 100, speed % 100);
    let read_average = average(reads, read_waits, read_bytes);
    let write_average = average(writes, write_waits, written_bytes);
    write!(text, " reads={reads} read_avg={read_average} read_max={largest_read} read_waits={read_waits}")
        .unwrap_or_default();
    write!(text, " writes={writes} write_avg={write_average} write_max={largest_write} write_waits={write_waits}")
        .unwrap_or_default();
    write!(text, " {} rcvbuf={receive} sndbuf={send} worker={worker} core={core} priority={priority}", connection.pace)
        .unwrap_or_default();
    write!(
        text,
        " mhz={} wifi_start={} wifi_end={}",
        context.system.clock_mhz(),
        connection.wifi_bars,
        context.system.wifi_bars()
    )
    .unwrap_or_default();
    let (longest, lost) = (millis_u64(tally.longest_lull), millis_u64(tally.lull_time));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_are_in_hundredths_of_a_megabyte() {
        let millis = |millis| Duration::from_millis(millis);
        assert_eq!([speed(3_456_789, millis(1000)), speed(1 << 32, millis(2500))], [346, 171_799]);
        assert_eq!([speed(300_000, millis(0)), speed(0, millis(9))], [0, 0]);
    }
}
