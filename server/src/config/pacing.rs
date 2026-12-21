//! The transfer pacing kept in the settings file.

use std::ops::RangeInclusive;

use super::field::Number;
use crate::platform::Io;

/// The memory the socket service gets unless set.
pub const SOCKET_SERVICE_BYTES: u32 = 0x40_0000;
/// What the socket service may be given.
const SOCKET_SERVICE_RANGE: RangeInclusive<u32> = 0x2_0000..=0x40_0000;
/// The socket service takes whole pages.
const PAGE_BYTES: u32 = 0x1000;

/// Whether the socket service may get `bytes`.
pub fn is_socket_service(bytes: u32) -> bool {
    SOCKET_SERVICE_RANGE.contains(&bytes) && bytes.is_multiple_of(PAGE_BYTES)
}

pub(super) static READ_SIZE: Number<u32> = Number {
    get: |settings| Some(settings.io.read_max as u32),
    set: |settings, bytes| settings.io.read_max = bytes.map_or(settings.io.read_max, |bytes: u32| bytes as usize),
    offered: &[],
    is_allowed: Io::is_call_size,
    is_optional: false,
};

pub(super) static WRITE_SIZE: Number<u32> = Number {
    get: |settings| Some(settings.io.write_max as u32),
    set: |settings, bytes| settings.io.write_max = bytes.map_or(settings.io.write_max, |bytes: u32| bytes as usize),
    offered: &[],
    is_allowed: Io::is_call_size,
    is_optional: false,
};

pub(super) static READ_PAUSE: Number<u32> = Number {
    get: |settings| Some(settings.io.read_pause_ms),
    set: |settings, milliseconds| settings.io.read_pause_ms = milliseconds.unwrap_or(settings.io.read_pause_ms),
    offered: &[],
    is_allowed: Io::is_pause,
    is_optional: false,
};

pub(super) static WRITE_PAUSE: Number<u32> = Number {
    get: |settings| Some(settings.io.write_pause_ms),
    set: |settings, milliseconds| settings.io.write_pause_ms = milliseconds.unwrap_or(settings.io.write_pause_ms),
    offered: &[],
    is_allowed: Io::is_pause,
    is_optional: false,
};

pub(super) static SOCKET_BUFFER: Number<u32> = Number {
    get: |settings| Some(settings.io.socket),
    set: |settings, bytes| settings.io.socket = bytes.unwrap_or(settings.io.socket),
    offered: &[],
    is_allowed: Io::is_socket_size,
    is_optional: false,
};

pub(super) static RECEIVE_BUFFER: Number<u32> = Number {
    get: |settings| Some(settings.io.receive_buffer),
    set: |settings, bytes| settings.io.receive_buffer = bytes.unwrap_or(settings.io.receive_buffer),
    offered: &[],
    is_allowed: Io::is_socket_size,
    is_optional: false,
};

pub(super) static SEND_BUFFER: Number<u32> = Number {
    get: |settings| Some(settings.io.send_buffer),
    set: |settings, bytes| settings.io.send_buffer = bytes.unwrap_or(settings.io.send_buffer),
    offered: &[],
    is_allowed: Io::is_socket_size,
    is_optional: false,
};

pub(super) static SOCKET_SERVICE: Number<u32> = Number {
    get: |settings| Some(settings.socket_service_bytes),
    set: |settings, bytes| settings.socket_service_bytes = bytes.unwrap_or(settings.socket_service_bytes),
    offered: &[],
    is_allowed: is_socket_service,
    is_optional: false,
};
