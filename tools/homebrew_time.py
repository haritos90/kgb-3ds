"""The signed time in homebrew.sha256, and what the tool refuses to sign.

The hash file's second line, signed<TAB><seconds>, is a time consoles trust
once its signature holds: they never take an older one, so a wrong time
signed once stays on every console that kept it. Before the tool writes a
time it refuses one earlier than the time the data branch holds, a file that
would lose the line the branch holds, and a time more than CLOCK_SECONDS from
a clock it does not own: the Date of a server's answer in the same run.

The line is renewed only with a new table, or once the time held is more
than RENEW_SECONDS old; on other days the run changes nothing, so the
published hash and signature change together and seldom. The signed time is
then at most seven days behind the latest run, eight with daily runs.
"""
import email.utils

SIGNED = "signed"
CLOCK_SECONDS = 3600
RENEW_SECONDS = 7 * 86400


class Refused(ValueError):
    """A time the tool will not sign; it writes nothing."""


def signed_time(text):
    """The second line's seconds, as consoles read them; None without one."""
    lines = (text or "").split("\n")
    seconds = lines[1].removeprefix(SIGNED + "\t") if len(lines) > 1 and lines[1].startswith(SIGNED + "\t") else ""
    return int(seconds) if seconds.isascii() and seconds.isdigit() else None


def is_due(held, digest, now):
    """Whether the hash file is written again: for another table, without a time, or old."""
    lines = (held or "").split("\n")
    time = signed_time(held)
    return lines[0] != digest or time is None or now - time > RENEW_SECONDS


def clock_time(date):
    """Seconds from an HTTP Date, such as GitHub's answer gives."""
    try:
        parsed = email.utils.parsedate_to_datetime(date)
    except (TypeError, ValueError):
        parsed = None
    if parsed is None or parsed.tzinfo is None:
        raise Refused(f"--clock {date!r} is not an HTTP date, such as a server's Date answer")
    return int(parsed.timestamp())


def check_signable(held, text, clock):
    """Raises when `text` may not replace `held`; `clock` None skips the clock."""
    was, time = signed_time(held), signed_time(text)
    if time is None:
        if was is not None:
            raise Refused(f"the hash file would lose the signed time {was} the data branch holds")
        return
    if was is not None and time < was:
        raise Refused(
            f"the run's time {time} is earlier than the signed time {was} the data branch holds; consoles never take"
            " an older time, so a wrong one there stops every later table until a release changes what consoles accept"
        )
    if clock is not None and abs(time - clock) > CLOCK_SECONDS:
        raise Refused(f"the run's time {time} is more than {CLOCK_SECONDS} seconds from the clock's {clock}")
