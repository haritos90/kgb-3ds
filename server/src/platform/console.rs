//! What the console reports about itself, and power.

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;

use super::{Media, Radio, Space};

/// At this charge or less, on battery, nothing installs.
const CRITICAL_BATTERY_PERCENT: u8 = 10;
/// What an install writes a minute: 1.5 MiB a second.
const INSTALL_BYTES_PER_MINUTE: u64 = 90 << 20;
/// Minutes of installing that one percent of charge lasts.
const MINUTES_PER_PERCENT: u64 = 2;
/// Charge the low-battery warning keeps in reserve.
const RESERVE_PERCENT: u64 = 10;
/// Room for a jump's parameter, and its HMAC's length.
pub const PARAMETER_BYTES: usize = 0x300;
pub const HMAC_BYTES: usize = 0x20;

#[derive(Clone, Debug, Default)]
pub struct SysInfo {
    pub model: String,
    pub is_new_3ds: bool,
    pub firmware: String,
    pub ip: String,
    /// Percent, when known.
    pub battery: Option<u8>,
    pub is_charging: bool,
    /// Bars, 0 to 3.
    pub wifi: u8,
    pub nand: Option<Space>,
    /// Room for DSiWare titles.
    pub twl: Option<Space>,
}

impl SysInfo {
    /// The charge when too low for any install.
    pub fn battery_critical(&self) -> Option<u8> {
        self.battery.filter(|byte| !self.is_charging && *byte <= CRITICAL_BATTERY_PERCENT)
    }

    /// Installs smaller than this last on battery; none while charging.
    pub fn battery_lasts_bytes(&self) -> Option<u64> {
        let charge = u64::from(self.battery.filter(|_| !self.is_charging)?);
        Some(charge.saturating_sub(RESERVE_PERCENT) * MINUTES_PER_PERCENT * INSTALL_BYTES_PER_MINUTE)
    }

    /// The charge when it may not last `size` bytes.
    pub fn battery_low(&self, size: u64) -> Option<u8> {
        self.battery_lasts_bytes().filter(|lasts| size >= *lasts).and(self.battery)
    }
}

/// One core's load in percent; none for the system's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreLoad {
    pub core: i32,
    pub percent: Option<u8>,
}

/// What the System screen reads live, read only when asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub cores: Vec<CoreLoad>,
    /// The app's heap.
    pub ram: Space,
    pub mhz: u32,
    /// The Wi-Fi network's name, when told.
    pub network: Option<String>,
    /// Degrees Celsius.
    pub heat: Option<i8>,
}

/// What a jump hands the title it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    /// The parameter's first bytes; zeros fill the rest.
    pub parameter: Vec<u8>,
    /// What the title may check before it reads the parameter.
    pub hmac: [u8; HMAC_BYTES],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Power {
    /// Closes the app and starts this title.
    Launch(u64, Media),
    /// Like `Launch`, handing the title what it is to open.
    LaunchWith(u64, Media, Arc<Handoff>),
    /// Closes the app and starts it again after an update.
    Restart,
    /// Closes the `.3dsx` app to start the loader's next file.
    Chainload,
    Reboot,
    Off,
}

impl Power {
    /// Whether the app closes into a title or program.
    #[deny(clippy::wildcard_enum_match_arm, reason = "a new way to leave must say whether it jumps")]
    pub fn is_jump(&self) -> bool {
        match self {
            Power::Launch(..) | Power::LaunchWith(..) | Power::Restart | Power::Chainload => true,
            Power::Reboot | Power::Off => false,
        }
    }
}

pub trait Console: Send + Sync {
    fn info(&self) -> SysInfo;
    /// The console's last known IPv4 address, without blocking.
    fn cached_ip(&self) -> Option<Ipv4Addr> {
        self.info().ip.parse().ok()
    }
    /// Wi-Fi strength, zero to three bars.
    fn wifi_bars(&self) -> u8 {
        self.info().wifi
    }
    /// The CPU clock in MHz; zero where unknown.
    fn clock_mhz(&self) -> u32 {
        0
    }
    /// Room for DSiWare; asked only before such an install.
    fn twl_space(&self) -> Option<Space> {
        self.info().twl
    }
    /// Who uses the Wi-Fi radio, where the console tells.
    fn radio(&self) -> Radio {
        Radio::default()
    }
    /// Load, memory and network as System reads them.
    fn live(&self) -> Option<Live> {
        None
    }
    /// Whether the app only ends now: no request starts.
    fn is_ending(&self) -> bool {
        false
    }
    /// Runs after the app has shut down cleanly.
    fn power(&self, _action: Power) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub trait Random: Send + Sync {
    /// Random bytes for a secret; fails rather than guess.
    fn secret(&self, buffer: &mut [u8]) -> io::Result<()>;

    /// Random bytes that guard nothing; zeros on a failure.
    fn random(&self, buffer: &mut [u8]) {
        if self.secret(buffer).is_err() {
            buffer.fill(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_warnings_follow_charge_and_size() {
        let on = |battery: u8, is_charging: bool| SysInfo { battery: Some(battery), is_charging, ..SysInfo::default() };
        let gb = 1u64 << 30;
        assert_eq!(on(10, false).battery_low(0), Some(10));
        assert_eq!(on(11, false).battery_low(0), None);
        // Four gigabytes take about 45 minutes.
        assert_eq!(on(32, false).battery_low(4 * gb), Some(32));
        assert_eq!(on(33, false).battery_low(4 * gb), None);
        assert_eq!(on(15, false).battery_low(gb), Some(15));
        assert_eq!(on(3, true).battery_low(4 * gb), None);
        assert_eq!(SysInfo::default().battery_low(4 * gb), None);
        assert_eq!(on(11, false).battery_lasts_bytes(), Some(2 * INSTALL_BYTES_PER_MINUTE));
        assert_eq!((on(10, false).battery_lasts_bytes(), on(50, true).battery_lasts_bytes()), (Some(0), None));
        assert_eq!(on(10, false).battery_critical(), Some(10));
        assert_eq!(on(11, false).battery_critical(), None);
        assert_eq!(on(10, true).battery_critical(), None);
        assert_eq!(SysInfo::default().battery_critical(), None);
    }
}
