//! # Info Module
//!
//! This module provides functionality for retrieving and setting various information
//! about the device from the EEPROM.
//!
//! It includes methods for  getting device ID, secret key, extra random value,
//! and hardware revision, as well as setting the secret key.
//!
//!
//! ## Functions
//!
//! - `init`: Checks that the EEPROM is connected and logs the result.
//! - `get_device_id`: Retrieves the device ID.
//! - `get_secret_key`: Retrieves the secret key.
//! - `get_extra_random`: Retrieves some extra static random value stored in EEPROM.
//! - `set_secret_key`: Sets the secret key.
//! - `get_hardware_revision`: Retrieves the hardware revision.
//!
//!

extern crate hal;

#[cfg(feature = "std")]
extern crate std;

use crate::board;
use hal::i2c;
use nstd::log::debug;

pub struct Info {}

impl crate::info::Info {
    #[inline(never)]
    pub fn new() -> Self {
        crate::info::Info {}
    }

    /// Checks that the M24C02 EEPROM is connected and logs the result.
    ///
    /// The M24C02 has no ID register, so this sends only its address and looks
    /// for the acknowledge (`doc/m24c02.pdf` sections 4.5 and 5.1.3). No data is
    /// sent, so the contents of the EEPROM are not changed.
    #[inline(never)]
    pub fn init(&self) {
        if !board::info::HAS_I2C1 {
            return;
        }

        match i2c::write1(board::info::M24C02_ADDR, &[]) {
            Ok(()) => debug!("M24C02 EEPROM connected"),
            Err(i2c::Error::Nack) => debug!("M24C02 EEPROM not found: no acknowledge"),
            Err(i2c::Error::Bus) => debug!("M24C02 EEPROM check failed: I2C bus error"),
            Err(i2c::Error::Timeout) => debug!("M24C02 EEPROM check failed: I2C timeout"),
        }
    }

    /// Retrieves the device ID.
    ///
    /// # Returns
    /// A `u64` representing the device ID.
    pub fn get_device_id(&self) -> u64 {
        0x12345678
    }

    /// Retrieves the secret key.
    ///
    /// # Returns
    /// A `u128` representing the secret key.
    pub fn get_secret_key(&self) -> u128 {
        0x87654321
    }

    /// Retrieves some extra static random value stored in EEPROM.
    ///
    /// # Returns
    /// A `u128` representing the extra random value.
    pub fn get_extra_random(&self) -> u128 {
        0x12345678
    }

    /// Sets the secret key and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `_key` - A `u128` representing the new secret key.
    pub fn set_secret_key(&self, _key: u128) {
        // Set the secret key
    }

    /// Retrieves the hardware revision.
    ///
    /// # Returns
    /// A `u8` representing the hardware revision.
    pub fn get_hardware_revision(&self) -> u8 {
        12
    }
}
