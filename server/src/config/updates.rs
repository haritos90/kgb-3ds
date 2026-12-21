//! How the app updates itself: one setting, three values.

/// What a launch does about a newer release.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppUpdates {
    /// Nothing is checked.
    Off,
    /// A newer release is downloaded and waits.
    #[default]
    Download,
    /// A newer release is downloaded and installed.
    Install,
}

/// Older files' check timing; only on or off is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FormerCheck {
    Off,
    Start,
    Daily,
    Weekly,
}

impl FormerCheck {
    /// In the order the older setting listed them.
    pub const ALL: [FormerCheck; 4] = [FormerCheck::Off, FormerCheck::Start, FormerCheck::Daily, FormerCheck::Weekly];

    /// Whether it checked at all.
    pub fn is_on(self) -> bool {
        self != FormerCheck::Off
    }
}

impl AppUpdates {
    /// In the order of the setting's options.
    pub const ALL: [AppUpdates; 3] = [AppUpdates::Off, AppUpdates::Download, AppUpdates::Install];

    /// A former check: off stays off, any other downloads.
    pub(super) fn of_check(check: FormerCheck) -> AppUpdates {
        if check.is_on() { AppUpdates::Download } else { AppUpdates::Off }
    }

    /// Whether a newer release is downloaded.
    pub fn downloads(self) -> bool {
        self != AppUpdates::Off
    }

    /// Whether a downloaded release installs at once.
    pub fn installs(self) -> bool {
        self == AppUpdates::Install
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_off_skips_the_check_at_launch() {
        assert_eq!(AppUpdates::ALL.map(AppUpdates::downloads), [false, true, true]);
        assert_eq!(AppUpdates::ALL.map(AppUpdates::installs), [false, false, true]);
    }

    #[test]
    fn former_checks_read_as_downloads_unless_off() {
        let read = FormerCheck::ALL.map(AppUpdates::of_check);
        let download = AppUpdates::Download;
        assert_eq!(read, [AppUpdates::Off, download, download, download]);
    }
}
