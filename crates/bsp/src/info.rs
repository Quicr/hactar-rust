//! # Info Module
//!
//! This module provides functionality for retrieving and setting various information
//! about the device from the EEPROM.
//!
//! It includes methods for getting and setting the device ID, secret key, extra
//! random value, and hardware version.
//!
//!
//! ## Functions
//!
//! - `init`: Checks that the EEPROM is connected, and formats it if it is blank.
//! - `format`: Erases all the fields and marks the EEPROM as formatted.
//! - `get_device_id`: Retrieves the device ID.
//! - `set_device_id`: Sets the device ID.
//! - `get_secret_key`: Retrieves the secret key.
//! - `set_secret_key`: Sets the secret key.
//! - `get_extra_random`: Retrieves some extra static random value stored in EEPROM.
//! - `set_extra_random`: Sets the extra static random value.
//! - `get_hardware_version`: Retrieves the hardware version.
//! - `set_hardware_version`: Sets the hardware version.
//!
//! ## EEPROM Layout
//!
//! Fields are packed with no gaps, and numbers are stored high byte first.
//!
//! | Offset | Bytes | Field                                 |
//! |--------|-------|---------------------------------------|
//! | 0      | 1     | config format, 1 for this layout      |
//! | 1      | 2     | hardware version                      |
//! | 3      | 4     | device ID                             |
//! | 7      | 16    | secret key                            |
//! | 23     | 16    | extra random                          |
//!

extern crate hal;

#[cfg(feature = "std")]
extern crate std;

use crate::board;
use hal::{i2c, m24c02};
use nstd::error;
use nstd::log::{warn};

const CONFIG_FORMAT_OFFSET: usize = 0;
const HARDWARE_VERSION_OFFSET: usize = 1;
const DEVICE_ID_OFFSET: usize = 3;
const SECRET_KEY_OFFSET: usize = 7;
const EXTRA_RANDOM_OFFSET: usize = 23;
const CONFIG_END: usize = 39;

/// Config format of the layout above.
const CONFIG_FORMAT: u8 = 1;
/// Config format read from a blank EEPROM.
const CONFIG_FORMAT_BLANK: u8 = 0xFF;

pub struct Info {}

impl crate::info::Info {
    #[inline(never)]
    pub fn new() -> Self {
        crate::info::Info {}
    }

    /// Checks that the M24C02 EEPROM is connected, logs the result, and formats
    /// the EEPROM if it is blank.
    #[inline(never)]
    pub fn init(&self) {
        if !board::info::HAS_I2C1 {
            return;
        }

        let mut config_format = [0u8; 1];
        match read(CONFIG_FORMAT_OFFSET, &mut config_format) {
            Ok(()) => () ,
            Err(i2c::Error::Nack) => error!("M24C02 EEPROM not found: no acknowledge"),
            Err(i2c::Error::Bus) => error!("M24C02 EEPROM check failed: I2C bus error"),
            Err(i2c::Error::Timeout) => error!("M24C02 EEPROM check failed: I2C timeout"),
        }

        // If the read failed this is still 0, so the EEPROM is left alone
        if config_format[0] == CONFIG_FORMAT_BLANK {
            if self.format().is_ok() {
                warn!("M24C02 EEPROM was blank, formatted it");
            }
        }
    }

    /// Sets the config format to 1 and all the other fields to 0. This erases
    /// the secret key.
    #[inline(never)]
    pub fn format(&self) -> Result<(), i2c::Error> {
        // Write the config format last. If power is lost part way through a
        // blank EEPROM still looks blank, and is formatted at the next start.
        let zeros = [0u8; CONFIG_END - HARDWARE_VERSION_OFFSET];
        write(HARDWARE_VERSION_OFFSET, &zeros)?;
        write(CONFIG_FORMAT_OFFSET, &[CONFIG_FORMAT])
    }

    /// Retrieves the device ID.
    ///
    /// # Returns
    /// A `u32` representing the device ID, or an error if the EEPROM could not
    /// be read.
    pub fn get_device_id(&self) -> Result<u32, i2c::Error> {
        let mut data = [0u8; 4];
        read(DEVICE_ID_OFFSET, &mut data)?;
        Ok(u32::from_be_bytes(data))
    }

    /// Sets the device ID and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `device_id` - A `u32` representing the new device ID.
    pub fn set_device_id(&self, device_id: u32) -> Result<(), i2c::Error> {
        write(DEVICE_ID_OFFSET, &device_id.to_be_bytes())
    }

    /// Retrieves the secret key.
    ///
    /// # Returns
    /// A `u128` representing the secret key, or an error if the EEPROM could not
    /// be read. The key is 0 if it has not been set since the last format.
    pub fn get_secret_key(&self) -> Result<u128, i2c::Error> {
        let mut data = [0u8; 16];
        read(SECRET_KEY_OFFSET, &mut data)?;
        Ok(u128::from_be_bytes(data))
    }

    /// Retrieves some extra static random value stored in EEPROM.
    ///
    /// # Returns
    /// A `u128` representing the extra random value, or an error if the EEPROM
    /// could not be read.
    pub fn get_extra_random(&self) -> Result<u128, i2c::Error> {
        let mut data = [0u8; 16];
        read(EXTRA_RANDOM_OFFSET, &mut data)?;
        Ok(u128::from_be_bytes(data))
    }

    /// Sets the extra static random value and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `extra_random` - A `u128` representing the new extra random value.
    pub fn set_extra_random(&self, extra_random: u128) -> Result<(), i2c::Error> {
        write(EXTRA_RANDOM_OFFSET, &extra_random.to_be_bytes())
    }

    /// Sets the secret key and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `key` - A `u128` representing the new secret key.
    pub fn set_secret_key(&self, key: u128) -> Result<(), i2c::Error> {
        write(SECRET_KEY_OFFSET, &key.to_be_bytes())
    }

    /// Retrieves the hardware version.
    ///
    /// # Returns
    /// A `u16` representing the hardware version, or an error if the EEPROM
    /// could not be read.
    pub fn get_hardware_version(&self) -> Result<u16, i2c::Error> {
        let mut data = [0u8; 2];
        read(HARDWARE_VERSION_OFFSET, &mut data)?;
        Ok(u16::from_be_bytes(data))
    }

    /// Sets the hardware version and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `version` - A `u16` representing the new hardware version.
    pub fn set_hardware_version(&self, version: u16) -> Result<(), i2c::Error> {
        write(HARDWARE_VERSION_OFFSET, &version.to_be_bytes())
    }
}

// Reads from the EEPROM on this board.
fn read(offset: usize, data: &mut [u8]) -> Result<(), i2c::Error> {
    if !board::info::HAS_I2C1 {
        return Err(i2c::Error::Nack); // no EEPROM to answer
    }
    m24c02::read(board::info::M24C02_ADDR, offset, data)
}

// Writes to the EEPROM on this board.
fn write(offset: usize, data: &[u8]) -> Result<(), i2c::Error> {
    if !board::info::HAS_I2C1 {
        return Err(i2c::Error::Nack); // no EEPROM to answer
    }
    m24c02::write(board::info::M24C02_ADDR, offset, data)
}
