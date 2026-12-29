//! Integers from bytes, hex, and IP formatting.

use std::fmt;
use std::net::IpAddr;

pub fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub fn u64_le(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

pub fn u16_be(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub fn u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub fn u64_be(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The bytes before the first zero, or all without one.
pub fn c_str(bytes: &[u8]) -> &[u8] {
    bytes.split(|byte| *byte == 0).next().unwrap_or_default()
}

/// Two upper-case hex digits a byte.
pub fn hex(bytes: &[u8]) -> String {
    fmt::from_fn(|formatter| bytes.iter().try_for_each(|byte| write!(formatter, "{byte:02X}"))).to_string()
}

/// Formats IPv4 directly; keeps IPv6 display on host builds.
#[derive(Clone, Copy)]
pub struct ShownIp(pub IpAddr);

impl fmt::Display for ShownIp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            IpAddr::V4(v4) => fmt::Display::fmt(&v4, formatter),
            #[cfg(target_os = "horizon")]
            IpAddr::V6(_) => Ok(()),
            #[cfg(not(target_os = "horizon"))]
            IpAddr::V6(v6) => fmt::Display::fmt(&v6, formatter),
        }
    }
}

/// Formats an IP without pulling `Ipv6Addr::Display` on 3DS.
pub fn ip_text(ip: IpAddr) -> String {
    ShownIp(ip).to_string()
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn reads_both_orders_and_writes_hex() {
        let bytes = [0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0];
        assert_eq!((u16_le(&bytes, 0), u16_be(&bytes, 0)), (Some(0x3412), Some(0x1234)));
        assert_eq!((u32_le(&bytes, 4), u32_be(&bytes, 4)), (Some(0xF0DE_BC9A), Some(0x9ABC_DEF0)));
        assert_eq!((u64_le(&bytes, 0), u64_be(&bytes, 0)), (Some(0xF0DE_BC9A_7856_3412), Some(0x1234_5678_9ABC_DEF0)));
        assert_eq!((u32_le(&bytes, 5), u64_le(&bytes, 1), u64_be(&bytes, 1)), (None, None, None));
        assert_eq!(hex(&[0, 0xAB, 0x10]), "00AB10");
    }

    #[test]
    fn text_ends_at_the_first_zero() {
        assert_eq!([c_str(b"ab\0c\0"), c_str(b"abc"), c_str(b"\0a"), c_str(b"")], [&b"ab"[..], b"abc", b"", b""]);
    }

    #[test]
    fn formats_ip_addresses() {
        assert_eq!(ip_text(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 2))), "192.168.1.2");
        assert_eq!(ShownIp(IpAddr::V6(Ipv6Addr::LOCALHOST)).to_string(), "::1");
    }
}
