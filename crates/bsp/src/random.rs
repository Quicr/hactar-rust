//! # Random Module
//!
//! Raw access to the STM32F405 hardware random number generator, described in
//! the Random number generator chapter of the RM0090 reference manual.
//!
//! The values are the direct output of the hardware, with no conditioning.
//! They may have less than 32 bits of entropy each, so do not use them as keys
//! or nonces. Use them to seed a cryptographic generator.
//!
//! If the hardware fails, these functions panic, so a value that they return can
//! always be used.

use core::ptr;

use hal::cpu;
use hal::cpu::*;

/// Number of status polls before giving up. A value takes at most 40 periods of
/// the 48 MHz RNG clock, which is 140 CPU cycles at 168 MHz.
#[cfg(not(feature = "std"))]
const MAX_POLLS: u32 = 50;

pub struct Random {}

impl Random {
    #[inline(never)]
    pub fn new() -> Self {
        Random {}
    }

    /// Turns on the RNG. The clocks must already be set up.
    ///
    /// # Panics
    ///
    /// If the hardware fails.
    #[inline(never)]
    pub fn init(&mut self) {
        hal::write!(RCC.ahb2enr[RNGEN;1], 1);
        hal::write!(RNG.cr[RNGEN;1], 1);

        // The first value after enabling the RNG must not be used.
        let _ = next_word();
    }

    /// Returns the next raw 32-bit value, waiting for it if needed.
    ///
    /// # Panics
    ///
    /// If the hardware fails, or `init` was not called.
    pub fn read(&mut self) -> u32 {
        next_word()
    }

    /// Fills `out` with raw values. Panics like [`read`](Self::read).
    pub fn fill(&mut self, out: &mut [u32]) {
        for word in out.iter_mut() {
            *word = self.read();
        }
    }

    /// Returns 128 raw bits, made from four values. Panics like
    /// [`read`](Self::read).
    pub fn u128(&mut self) -> u128 {
        let mut value: u128 = 0;
        for _ in 0..4 {
            value = (value << 32) | u128::from(self.read());
        }
        value
    }
}

#[cfg(not(feature = "std"))]
fn next_word() -> u32 {
    for _ in 0..MAX_POLLS {
        // Read once, so that the error and ready flags are from the same moment.
        let sr = hal::read!(RNG.sr);
        if sr & (1 << RNG::sr::SEIS) != 0 {
            panic!("RNG seed error");
        }
        if sr & (1 << RNG::sr::CEIS) != 0 {
            panic!("RNG clock error");
        }
        if sr & (1 << RNG::sr::DRDY) != 0 {
            return hal::read!(RNG.dr);
        }
    }
    panic!("RNG timeout");
}

/// The simulator has no RNG, so use the randomly seeded std hasher instead.
#[cfg(feature = "std")]
fn next_word() -> u32 {
    extern crate std;
    use std::hash::{BuildHasher, Hasher};

    let hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.finish() as u32
}
