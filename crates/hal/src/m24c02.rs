//! # M24C02 Module
//!
//! Driver for the M24C02 EEPROM (256 bytes) on the I2C1 bus. Call `i2c::init1`
//! first. Section numbers refer to `doc/m24c02.pdf`.
//!
//! ## Functions
//!
//! - `read`: Reads bytes from the EEPROM.
//! - `write`: Writes bytes to the EEPROM.
//!
//! The `addr` argument of both is the device address in the same form as for the
//! `i2c` module, such as `M24C02_ADDR` in the bsp `board` module.

use super::i2c;

const SIZE: usize = 256;
const PAGE_SIZE: usize = 16;

// Number of times to check if a write has finished before giving up. A check
// takes at least 100 us at 100 kHz, so this is over 10 ms; a write takes up
// to 5 ms.
const MAX_READY_CHECKS: u32 = 100;

/// Fills `data` with bytes read from the EEPROM starting at `offset`
/// (sections 5.2.1 and 5.2.3).
pub fn read(addr: u8, offset: usize, data: &mut [u8]) -> Result<(), i2c::Error> {
    assert!(offset + data.len() <= SIZE);

    i2c::write_read1(addr, &[offset as u8], data)
}

/// Writes `data` to the EEPROM starting at `offset`, and returns once it has
/// been stored.
///
/// A single write can not cross into the next page (section 5.1.2), so this
/// does one write for each page.
pub fn write(addr: u8, offset: usize, data: &[u8]) -> Result<(), i2c::Error> {
    assert!(offset + data.len() <= SIZE);

    let mut offset = offset;
    let mut rest = data;
    while !rest.is_empty() {
        let room = PAGE_SIZE - offset % PAGE_SIZE;
        let len = rest.len().min(room);

        // the offset is sent first, then the data
        let mut buffer = [0u8; 1 + PAGE_SIZE];
        buffer[0] = offset as u8;
        buffer[1..1 + len].copy_from_slice(&rest[..len]);
        i2c::write1(addr, &buffer[..1 + len])?;
        wait_ready(addr)?;

        offset += len;
        rest = &rest[len..];
    }
    Ok(())
}

// Waits for a write to finish. Until then the EEPROM does not acknowledge its
// address (section 5.1.3).
fn wait_ready(addr: u8) -> Result<(), i2c::Error> {
    for _ in 0..MAX_READY_CHECKS {
        let result = i2c::write1(addr, &[]);
        if result != Err(i2c::Error::Nack) {
            return result;
        }
    }
    Err(i2c::Error::Nack)
}
