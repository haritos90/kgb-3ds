//! SNTP packets, after RFC 4330.

use super::SECOND_MS;

pub const PACKET_BYTES: usize = 48;
pub const PORT: u16 = 123;
/// Seconds from 1900 to 2000.
pub const Y2K_SECONDS: i64 = 3_155_673_600;
/// Leap 0, version 4, client mode.
const CLIENT: u8 = 0x23;
const MODE_SERVER: u8 = 4;
const LEAP_UNSYNCHRONIZED: u8 = 3;
const STRATUM_KISS: u8 = 0;
const STRATUM_WORST: u8 = 15;
const REFERENCE_ID: usize = 12;
const ORIGINATE: usize = 24;
const RECEIVE: usize = 32;
const TRANSMIT: usize = 40;
/// Seconds in one NTP era of 2^32 seconds.
const ERA_SECONDS: i64 = 1 << 32;
/// Timestamps below this belong to the era from 2036.
const ERA_ONE_BELOW: u64 = 0x8000_0000;
/// Half a millisecond, rounding fractions to the nearest.
const HALF_FRACTION: u64 = 1 << 31;

/// A timestamp: seconds since 1900 above, a fraction below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp(pub u64);

impl Stamp {
    fn at(packet: &[u8], offset: usize) -> Stamp {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&packet[offset..offset + 8]);
        Stamp(u64::from_be_bytes(bytes))
    }

    /// Milliseconds since 2000, the era read as RFC 4330 says.
    pub fn to_ms(self) -> i64 {
        let seconds = self.0 >> 32;
        let era = if seconds < ERA_ONE_BELOW { ERA_SECONDS } else { 0 };
        let fraction_ms = ((self.0 & 0xFFFF_FFFF) * SECOND_MS as u64 + HALF_FRACTION) >> 32;
        (seconds as i64 + era - Y2K_SECONDS) * SECOND_MS + fraction_ms as i64
    }

    pub fn from_ms(milliseconds: i64) -> Stamp {
        let seconds = (milliseconds.div_euclid(SECOND_MS) + Y2K_SECONDS).rem_euclid(ERA_SECONDS) as u64;
        let fraction = ((milliseconds.rem_euclid(SECOND_MS) as u64) << 32) / SECOND_MS as u64;
        Stamp(seconds << 32 | fraction)
    }
}

/// A client request carrying `sent`, which the server echoes.
pub fn request(sent: Stamp) -> [u8; PACKET_BYTES] {
    let mut packet = [0u8; PACKET_BYTES];
    packet[0] = CLIENT;
    packet[TRANSMIT..TRANSMIT + 8].copy_from_slice(&sent.0.to_be_bytes());
    packet
}

/// Why a reply was dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Fewer bytes than a packet.
    Short(usize),
    /// Not a server's answer to this request.
    Unrelated,
    /// The server asks to be left alone, such as `RATE`.
    Kiss(String),
    /// The server's own clock is unset.
    Unsynchronized,
}

/// Network time on arrival, corrected by the round trip.
pub fn read(reply: &[u8], sent: Stamp, round_trip_ms: i64) -> Result<i64, Refusal> {
    if reply.len() < PACKET_BYTES {
        return Err(Refusal::Short(reply.len()));
    }
    let (leap, mode, stratum) = (reply[0] >> 6, reply[0] & 7, reply[1]);
    let transmit = Stamp::at(reply, TRANSMIT);
    if mode != MODE_SERVER || Stamp::at(reply, ORIGINATE) != sent || transmit.0 == 0 {
        return Err(Refusal::Unrelated);
    }
    if stratum == STRATUM_KISS {
        let code = &reply[REFERENCE_ID..REFERENCE_ID + 4];
        return Err(Refusal::Kiss(
            code.iter().filter(|byte| byte.is_ascii_graphic()).map(|byte| char::from(*byte)).collect(),
        ));
    }
    if leap == LEAP_UNSYNCHRONIZED || stratum > STRATUM_WORST {
        return Err(Refusal::Unsynchronized);
    }
    let received = Stamp::at(reply, RECEIVE);
    let held = if received.0 == 0 { 0 } else { (transmit.to_ms() - received.to_ms()).max(0) };
    let travel = (round_trip_ms - held).max(0);
    Ok(transmit.to_ms() + travel / 2)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// 26 Nov 2026, 13:05:14 UTC.
    pub const NOON: i64 = 849_013_514_000;

    /// A server's reply to `request`, sent at `transmit`.
    pub fn reply(request: &[u8], receive: i64, transmit: i64) -> Vec<u8> {
        let mut packet = vec![0u8; PACKET_BYTES];
        packet[0] = 0x24;
        packet[1] = 2;
        packet[ORIGINATE..ORIGINATE + 8].copy_from_slice(&request[TRANSMIT..TRANSMIT + 8]);
        packet[RECEIVE..RECEIVE + 8].copy_from_slice(&Stamp::from_ms(receive).0.to_be_bytes());
        packet[TRANSMIT..TRANSMIT + 8].copy_from_slice(&Stamp::from_ms(transmit).0.to_be_bytes());
        packet
    }

    #[test]
    fn a_request_carries_the_nonce_and_nothing_else() {
        let packet = request(Stamp(0x0102_0304_0506_0708));
        assert_eq!((packet[0], &packet[TRANSMIT..]), (0x23, &[1, 2, 3, 4, 5, 6, 7, 8][..]));
        assert!(packet[1..TRANSMIT].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn stamps_read_back_in_both_eras() {
        assert_eq!(Stamp::from_ms(NOON + 250).to_ms(), NOON + 250);
        assert_eq!(Stamp::from_ms(0).0 >> 32, Y2K_SECONDS as u64);
        // 2040 lies past the first era's end in 2036.
        let later = 40 * 365 * 86_400 * SECOND_MS;
        assert!(Stamp::from_ms(later).0 >> 32 < ERA_ONE_BELOW);
        assert_eq!(Stamp::from_ms(later).to_ms(), later);
    }

    #[test]
    fn the_reply_counts_half_the_travel_time() {
        let sent = Stamp(42);
        let asked = request(sent);
        assert_eq!(read(&reply(&asked, NOON, NOON + 10), sent, 110), Ok(NOON + 60));
        // Time moves forward even past a slow local clock.
        assert_eq!(read(&reply(&asked, NOON, NOON + 10), sent, 4), Ok(NOON + 10));
        let mut no_receive = reply(&asked, NOON, NOON + 10);
        no_receive[RECEIVE..RECEIVE + 8].fill(0);
        assert_eq!(read(&no_receive, sent, 100), Ok(NOON + 60));
    }

    #[test]
    fn refused_and_foreign_replies_are_named() {
        let sent = Stamp(42);
        let good = reply(&request(sent), NOON, NOON);
        assert_eq!(read(&good[..47], sent, 0), Err(Refusal::Short(47)));
        assert_eq!(read(&good, Stamp(43), 0), Err(Refusal::Unrelated));
        let edit = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut packet = good.clone();
            change(&mut packet);
            read(&packet, sent, 0)
        };
        assert_eq!(edit(&|packet| packet[0] = 0x23), Err(Refusal::Unrelated));
        assert_eq!(edit(&|packet| packet[TRANSMIT..].fill(0)), Err(Refusal::Unrelated));
        assert_eq!(edit(&|packet| packet[0] = 0xE4), Err(Refusal::Unsynchronized));
        assert_eq!(edit(&|packet| packet[1] = 16), Err(Refusal::Unsynchronized));
        let kiss = |packet: &mut Vec<u8>| {
            packet[1] = 0;
            packet[REFERENCE_ID..REFERENCE_ID + 4].copy_from_slice(b"RATE");
        };
        assert_eq!(edit(&kiss), Err(Refusal::Kiss("RATE".into())));
    }
}
