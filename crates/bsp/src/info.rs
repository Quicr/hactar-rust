//! # Info Module
//!
//! This module provides functionality for retrieving and setting various information
//! about the device from the EEPROM.
//!
//! It includes methods for getting and setting the device ID, secret key, extra
//! random value, and hardware version.
//!
//! All of them log an error and panic if the EEPROM can not be read or written. On a board that
//! has no EEPROM, all the fields are 0 and setting them does nothing.
//!
//! Each field is only read from the EEPROM the first time, and then kept in memory. Setting a
//! field clears the copy of that one, so that the next read of it is from the EEPROM. `format`
//! clears all of them.
//! The cache is in `Info`, so only use one `Info`, which is the one in `BSP`.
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
use core::cell::Cell;
use hal::{i2c, m24c02};
use nstd::error;
use nstd::log::warn;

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

pub struct Info {
    // The bytes of each field, or `None` if it has to be read from the EEPROM
    hardware_version: Cell<Option<[u8; 2]>>,
    device_id: Cell<Option<[u8; 4]>>,
    secret_key: Cell<Option<[u8; 16]>>,
    extra_random: Cell<Option<[u8; 16]>>,
}

impl crate::info::Info {
    #[inline(never)]
    pub fn new() -> Self {
        crate::info::Info {
            hardware_version: Cell::new(None),
            device_id: Cell::new(None),
            secret_key: Cell::new(None),
            extra_random: Cell::new(None),
        }
    }

    /// Checks that the M24C02 EEPROM is connected, and formats it if it is blank.
    #[inline(never)]
    pub fn init(&self) {
        if !board::info::HAS_EEPROM {
            return;
        }

        let mut config_format = [0u8; 1];
        read(CONFIG_FORMAT_OFFSET, &mut config_format);
        if config_format[0] == CONFIG_FORMAT_BLANK {
            self.format();
            warn!("M24C02 EEPROM was blank, formatted it");
        }
    }

    /// Sets the config format to 1 and all the other fields to 0. This erases
    /// the secret key.
    #[inline(never)]
    pub fn format(&self) {
        self.hardware_version.set(None);
        self.device_id.set(None);
        self.secret_key.set(None);
        self.extra_random.set(None);

        // Write the config format last. If power is lost part way through a
        // blank EEPROM still looks blank, and is formatted at the next start.
        let zeros = [0u8; CONFIG_END - HARDWARE_VERSION_OFFSET];
        write(HARDWARE_VERSION_OFFSET, &zeros);
        write(CONFIG_FORMAT_OFFSET, &[CONFIG_FORMAT]);
    }

    /// Retrieves the device ID.
    ///
    /// # Returns
    /// A `u32` representing the device ID.
    pub fn get_device_id(&self) -> u32 {
        u32::from_be_bytes(read_cached(&self.device_id, DEVICE_ID_OFFSET))
    }

    /// Sets the device ID and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `device_id` - A `u32` representing the new device ID.
    pub fn set_device_id(&self, device_id: u32) {
        self.device_id.set(None);
        write(DEVICE_ID_OFFSET, &device_id.to_be_bytes());
    }

    /// Retrieves the secret key.
    ///
    /// # Returns
    /// A `u128` representing the secret key. It is 0 if it has not been set
    /// since the last format.
    pub fn get_secret_key(&self) -> u128 {
        u128::from_be_bytes(read_cached(&self.secret_key, SECRET_KEY_OFFSET))
    }

    /// Retrieves some extra static random value stored in EEPROM.
    ///
    /// # Returns
    /// A `u128` representing the extra random value.
    pub fn get_extra_random(&self) -> u128 {
        u128::from_be_bytes(read_cached(&self.extra_random, EXTRA_RANDOM_OFFSET))
    }

    /// Sets the extra static random value and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `extra_random` - A `u128` representing the new extra random value.
    pub fn set_extra_random(&self, extra_random: u128) {
        self.extra_random.set(None);
        write(EXTRA_RANDOM_OFFSET, &extra_random.to_be_bytes());
    }

    /// Sets the secret key and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `key` - A `u128` representing the new secret key.
    pub fn set_secret_key(&self, key: u128) {
        self.secret_key.set(None);
        write(SECRET_KEY_OFFSET, &key.to_be_bytes());
    }

    /// Retrieves the hardware version.
    ///
    /// # Returns
    /// A `u16` representing the hardware version.
    pub fn get_hardware_version(&self) -> u16 {
        u16::from_be_bytes(read_cached(&self.hardware_version, HARDWARE_VERSION_OFFSET))
    }

    /// Sets the hardware version and stores it in EEPROM.
    ///
    /// # Arguments
    /// * `version` - A `u16` representing the new hardware version.
    pub fn set_hardware_version(&self, version: u16) {
        self.hardware_version.set(None);
        write(HARDWARE_VERSION_OFFSET, &version.to_be_bytes());
    }
}

// Returns the field in `cache`, after reading it from the EEPROM if it is not there.
fn read_cached<const N: usize>(cache: &Cell<Option<[u8; N]>>, offset: usize) -> [u8; N] {
    if let Some(data) = cache.get() {
        return data;
    }
    let mut data = [0u8; N];
    read(offset, &mut data);
    cache.set(Some(data));
    data
}

// Reads from the EEPROM on this board. Panics if that fails.
fn read(offset: usize, data: &mut [u8]) {
    if !board::info::HAS_EEPROM {
        data.fill(0); // no EEPROM
        return;
    }
    if let Err(err) = m24c02::read(board::info::M24C02_ADDR, offset, data) {
        fail(err);
    }
}

// Writes to the EEPROM on this board. Panics if that fails.
fn write(offset: usize, data: &[u8]) {
    if !board::info::HAS_EEPROM {
        return; // no EEPROM
    }
    if let Err(err) = m24c02::write(board::info::M24C02_ADDR, offset, data) {
        fail(err);
    }
}

// Logs the error, as the panic handler does not print anything, and panics.
#[inline(never)]
fn fail(err: i2c::Error) -> ! {
    match err {
        i2c::Error::Nack => error!("M24C02 EEPROM failed: no acknowledge"),
        i2c::Error::Bus => error!("M24C02 EEPROM failed: I2C bus error"),
        i2c::Error::Timeout => error!("M24C02 EEPROM failed: I2C timeout"),
    }
    panic!("M24C02 EEPROM failed");
}

#[cfg(all(test, feature = "board-sim"))]
mod tests {
    use super::*;

    #[test]
    fn test_no_eeprom() {
        // the simulator has no EEPROM, so nothing is stored and nothing panics
        let info = Info::new();
        info.init();
        info.format();
        info.set_device_id(7);
        info.set_secret_key(7);
        info.set_extra_random(7);
        info.set_hardware_version(7);
        assert_eq!(info.get_device_id(), 0);
        assert_eq!(info.get_secret_key(), 0);
        assert_eq!(info.get_extra_random(), 0);
        assert_eq!(info.get_hardware_version(), 0);
    }

    #[test]
    fn test_cache() {
        /// Puts values in the cache that are not the ones in the EEPROM, which are all 0
        fn fill(info: &Info) {
            info.hardware_version.set(Some([0, 1]));
            info.device_id.set(Some([0, 0, 0, 2]));
            info.secret_key.set(Some(3u128.to_be_bytes()));
            info.extra_random.set(Some(4u128.to_be_bytes()));
        }
        fn get(info: &Info) -> (u16, u32, u128, u128) {
            (
                info.get_hardware_version(),
                info.get_device_id(),
                info.get_secret_key(),
                info.get_extra_random(),
            )
        }
        let info = Info::new();

        // the first read is from the EEPROM, and is kept
        assert_eq!(get(&info), (0, 0, 0, 0));
        assert_eq!(info.hardware_version.get(), Some([0; 2]));
        assert_eq!(info.device_id.get(), Some([0; 4]));
        assert_eq!(info.secret_key.get(), Some([0; 16]));
        assert_eq!(info.extra_random.get(), Some([0; 16]));

        // later reads are from the cache
        fill(&info);
        assert_eq!(get(&info), (1, 2, 3, 4));
        assert_eq!(get(&info), (1, 2, 3, 4));

        // after a field is set, only that one is read from the EEPROM again
        info.set_hardware_version(7);
        assert_eq!(get(&info), (0, 2, 3, 4));
        fill(&info);
        info.set_device_id(7);
        assert_eq!(get(&info), (1, 0, 3, 4));
        fill(&info);
        info.set_secret_key(7);
        assert_eq!(get(&info), (1, 2, 0, 4));
        fill(&info);
        info.set_extra_random(7);
        assert_eq!(get(&info), (1, 2, 3, 0));

        // format changes all of them
        fill(&info);
        info.format();
        assert_eq!(get(&info), (0, 0, 0, 0));
    }
}
