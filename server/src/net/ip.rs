//! IP address formatting without IPv6 formatting code on 3DS.

use std::fmt;
use std::net::IpAddr;

/// Formats IPv4 directly; preserves IPv6 display on host builds.
#[derive(Clone, Copy)]
pub struct ShownIp(pub IpAddr);

impl fmt::Display for ShownIp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            IpAddr::V4(v4) => fmt::Display::fmt(&v4, f),
            #[cfg(target_os = "horizon")]
            IpAddr::V6(_) => Ok(()),
            #[cfg(not(target_os = "horizon"))]
            IpAddr::V6(v6) => fmt::Display::fmt(&v6, f),
        }
    }
}

/// Formats `ip` as text without pulling `Ipv6Addr::Display` on 3DS.
pub fn ip_text(ip: IpAddr) -> String {
    ShownIp(ip).to_string()
}
