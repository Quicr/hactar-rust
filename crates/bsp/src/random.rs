//! # Random Module
//!
//! Raw access to the STM32F405 hardware random number generator, described in
//! the Random number generator chapter of the RM0090 reference manual.
//!
//! The values are the direct output of the hardware, with no conditioning.
//! They may have less than 32 bits of entropy each, so do not use them as keys
//! or nonces. Use them to seed a cryptographic generator.

use core::ptr;

use hal::cpu;
use hal::cpu::*;

/// Number of status polls before giving up. A value takes at most 40 periods of
/// the 48 MHz RNG clock, which is 140 CPU cycles at 168 MHz.
#[cfg(not(feature = "std"))]
const MAX_POLLS: u32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The hardware found a fault in the noise source.
    Seed,
    /// The 48 MHz clock is missing or too slow.
    Clock,
    /// No value was ready in time. Also returned if `init` was not called.
    Timeout,
}

pub struct Random {}

impl Random {
    #[inline(never)]
    pub fn new() -> Self {
        Random {}
    }

    /// Turns on the RNG. The clocks must already be set up.
    #[inline(never)]
    pub fn init(&mut self) {
        hal::write!(RCC.ahb2enr[RNGEN;1], 1);
        self.restart();
    }

    /// Returns the next raw 32-bit value, waiting for it if needed.
    ///
    /// On an error the RNG is restarted, so the caller can try again.
    pub fn read(&mut self) -> Result<u32, Error> {
        let result = next_word();
        if result.is_err() {
            self.restart();
        }
        result
    }

    /// Fills `out` with raw values. On an error, ignore the contents of `out`.
    pub fn fill(&mut self, out: &mut [u32]) -> Result<(), Error> {
        for word in out.iter_mut() {
            *word = self.read()?;
        }
        Ok(())
    }

    /// Returns 128 raw bits, made from four values.
    pub fn u128(&mut self) -> Result<u128, Error> {
        let mut value: u128 = 0;
        for _ in 0..4 {
            value = (value << 32) | u128::from(self.read()?);
        }
        Ok(value)
    }

    /// Clears any errors and restarts the RNG.
    fn restart(&mut self) {
        // Writing 0 clears the error flags. The other bits are read only.
        hal::write!(RNG.sr, 0);
        hal::write!(RNG.cr[RNGEN;1], 0);
        hal::write!(RNG.cr[RNGEN;1], 1);

        // The first value after enabling the RNG must not be used.
        let _ = next_word();
    }
}

#[cfg(not(feature = "std"))]
fn next_word() -> Result<u32, Error> {
    for _ in 0..MAX_POLLS {
        // Read once, so that the error and ready flags are from the same moment.
        let sr = hal::read!(RNG.sr);
        if sr & (1 << RNG::sr::SEIS) != 0 {
            return Err(Error::Seed);
        }
        if sr & (1 << RNG::sr::CEIS) != 0 {
            return Err(Error::Clock);
        }
        if sr & (1 << RNG::sr::DRDY) != 0 {
            return Ok(hal::read!(RNG.dr));
        }
    }
    Err(Error::Timeout)
}

/// The simulator has no RNG, so use the randomly seeded std hasher instead.
#[cfg(feature = "std")]
fn next_word() -> Result<u32, Error> {
    extern crate std;
    use std::hash::{BuildHasher, Hasher};

    let hasher = std::collections::hash_map::RandomState::new().build_hasher();
    Ok(hasher.finish() as u32)
}
