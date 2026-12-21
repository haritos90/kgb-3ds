//! Random numbers from the console's ps:ps service, for both clients.

use std::num::NonZeroU32;

use ctru::services::ps::Ps;
use rand_core::{CryptoRng, RngCore, impls};
use server::net::https::Random;

/// A custom rand_core code: ps:ps refused.
const REFUSED: NonZeroU32 = NonZeroU32::MAX;

/// Random numbers from ps:ps; failures are kept.
pub struct ConsoleRandom<'a> {
    ps: &'a Ps,
    has_failed: bool,
}

impl<'a> ConsoleRandom<'a> {
    pub fn new(ps: &'a Ps) -> ConsoleRandom<'a> {
        ConsoleRandom { ps, has_failed: false }
    }

    pub fn ps(&self) -> &'a Ps {
        self.ps
    }
}

impl Random for ConsoleRandom<'_> {
    /// Whether an infallible fill failed and left its bytes unset.
    fn has_failed(&self) -> bool {
        self.has_failed
    }
}

impl RngCore for ConsoleRandom<'_> {
    fn next_u32(&mut self) -> u32 {
        impls::next_u32_via_fill(self)
    }

    fn next_u64(&mut self) -> u64 {
        impls::next_u64_via_fill(self)
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.has_failed |= self.try_fill_bytes(dest).is_err();
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.ps.generate_random_bytes(dest).map_err(|_| REFUSED.into())
    }
}

impl CryptoRng for ConsoleRandom<'_> {}
