//! When an update check starts by itself: once each launch.

use crate::period::UPDATE_CHECK_SETTLE;

/// What the schedule weighs.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Seconds since launch.
    pub uptime: u64,
    /// A check was tried since launch.
    pub has_run: bool,
    pub has_wifi: bool,
    /// Held back: a write would slow, or its question waits.
    pub is_held: bool,
}

/// Whether a check should start by itself now.
pub fn is_due(moment: &Moment) -> bool {
    let is_settled = moment.uptime >= UPDATE_CHECK_SETTLE.as_secs();
    !moment.has_run && is_settled && moment.has_wifi && !moment.is_held
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_start() -> Moment {
        Moment { uptime: UPDATE_CHECK_SETTLE.as_secs(), has_run: false, has_wifi: true, is_held: false }
    }

    #[test]
    fn a_check_runs_once_each_launch_once_settled() {
        assert!(is_due(&at_start()));
        assert!(!is_due(&Moment { has_run: true, ..at_start() }));
        assert!(!is_due(&Moment { uptime: UPDATE_CHECK_SETTLE.as_secs() - 1, ..at_start() }));
        assert!(is_due(&Moment { uptime: 3600, ..at_start() }));
    }

    #[test]
    fn it_waits_for_wifi_and_for_writes_to_end() {
        assert!(!is_due(&Moment { has_wifi: false, ..at_start() }));
        assert!(!is_due(&Moment { is_held: true, ..at_start() }));
    }

    #[test]
    fn a_check_held_for_its_question_runs_once_released() {
        let waiting = Moment { is_held: true, uptime: 3600, ..at_start() };
        assert!(!is_due(&waiting));
        // Answered long after the start, it checks at once.
        assert!(is_due(&Moment { is_held: false, ..waiting }));
    }
}
