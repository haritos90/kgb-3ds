//! Live readings: load, memory, Wi-Fi, power.

use ctru::linear::LinearAllocator;
use ctru::os::MemRegion;
use ctru_sys::{ACU_GetSSID, ACU_GetSSIDLength, envGetHeapSize, envGetLinearHeapSize, osGetApplicationMemType};

pub use server::platform::CoreLoad;
use server::platform::Space;

use super::info::text_until_nul;
use super::{Plat, clock_mhz, wifi_bars};
use crate::platform::{Areas, Memory, Readings, application_area};

/// The longest network name Wi-Fi allows.
const SSID_MAX_BYTES: usize = 32;
/// The most signal bars.
const MAX_WIFI_BARS: u8 = 3;

/// The allocator's own count, as newlib lays it out.
#[repr(C)]
struct Mallinfo {
    arena: usize,
    unused: [usize; 6],
    /// Bytes handed out.
    uordblks: usize,
    fordblks: usize,
    keepcost: usize,
}

unsafe extern "C" {
    fn mallinfo() -> Mallinfo;
}

/// The name of the Wi-Fi network in use, when told.
pub(super) fn network() -> Option<String> {
    let mut length = 0u32;
    let mut name = [0u8; SSID_MAX_BYTES + 1];
    // SAFETY: the pointer is to a live local.
    let has_length = unsafe { ACU_GetSSIDLength(&raw mut length) } >= 0;
    // SAFETY: `name` fits any SSID and its NUL.
    let known = has_length && unsafe { ACU_GetSSID(name.as_mut_ptr().cast()) } >= 0;
    // The length may count padding; the name ends at NUL.
    (known && length > 0).then(|| text_until_nul(&name[..(length as usize).min(SSID_MAX_BYTES)]))
}

/// The size of the app's heap.
pub fn heap_bytes() -> u64 {
    // SAFETY: reads a libctru global; takes nothing.
    u64::from(unsafe { envGetHeapSize() })
}

/// A memory area's size and what is free of it.
fn area(region: MemRegion) -> Space {
    let (total, used) = (region.size() as u64, region.used() as u64);
    Space { free: total.saturating_sub(used), total }
}

impl Plat {
    pub fn readings(&self) -> Readings {
        let heap_bytes = heap_bytes();
        // SAFETY: newlib's count, returned by value.
        let heap = Space { free: heap_bytes.saturating_sub(unsafe { mallinfo() }.uordblks as u64), total: heap_bytes };
        let linear = Space {
            free: u64::from(LinearAllocator::free_space()),
            // SAFETY: reads a libctru global; takes nothing.
            total: u64::from(unsafe { envGetLinearHeapSize() }),
        };
        let limit = area(MemRegion::Application);
        // SAFETY: reads the kernel configuration page; takes nothing.
        let memory_type = unsafe { osGetApplicationMemType() };
        let areas = Areas {
            application: application_area(limit, memory_type),
            system: area(MemRegion::System),
            base: area(MemRegion::Base),
        };
        let cached = self.cached_status();
        Readings {
            cores: self.load(),
            mhz: clock_mhz(self.is_new_3ds),
            memory: Memory { heap, linear, limit, areas },
            wifi: wifi_bars().min(MAX_WIFI_BARS),
            network: cached.network,
            battery: cached.battery.level,
            is_charging: cached.battery.is_charging,
            heat: cached.heat,
        }
    }
}
