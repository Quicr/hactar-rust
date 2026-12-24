//! # I2C Module
//!
//! This module provides blocking master access to devices on the I2C1 bus.
//! The bus runs at 100 kHz (standard mode) with 7-bit addressing.
//!
//! ## Functions
//!
//! - `init1`: Initializes the I2C1 peripheral and its pins.
//! - `write1`: Writes bytes to a device.
//! - `read1`: Reads bytes from a device.
//! - `write_read1`: Writes bytes, then reads with a repeated start. Use this to
//!   read a device register or an EEPROM location.
//!
//! ## Addresses
//!
//! Device addresses are the 7-bit address shifted left by one bit, for example
//! `0x50 << 1`. This is the form used by the `*_ADDR` constants in the bsp
//! `board` module. The read/write bit is added here.
//!
//! ## Example
//!
//! ```rust
//! use hal::{clock, cpu, gpio, i2c};
//!
//! cpu::init();
//! clock::init(16_000_000);
//! gpio::init();
//!
//! let scl = gpio::Pin(cpu::GPIOB, 6);
//! let sda = gpio::Pin(cpu::GPIOB, 7);
//! i2c::init1(scl, sda);
//!
//! // Read 4 bytes starting at location 0 of an EEPROM
//! let mut data = [0u8; 4];
//! match i2c::write_read1(0x50 << 1, &[0], &mut data) {
//!     Ok(()) => println!("data: {:?}", data),
//!     Err(e) => println!("I2C error: {:?}", e),
//! }
//! ```

#[cfg(feature = "stm32f405")]
use core::ptr;

#[cfg(feature = "stm32f405")]
use super::cpu;
#[cfg(feature = "stm32f405")]
use super::cpu::*;
use super::gpio;

#[cfg(feature = "stm32f405")]
use super::cpu::I2C as I2C1;

/// Why a transfer failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The device did not acknowledge its address or a data byte. An EEPROM
    /// also does this while it is busy with an internal write.
    Nack,
    /// Bus error or lost arbitration.
    Bus,
    /// The bus stayed busy or the transfer stopped making progress.
    Timeout,
}

#[cfg(feature = "stm32f072")]
#[inline(never)]
pub fn init1(scl_pin: gpio::Pin, sda_pin: gpio::Pin) {
    let _ = (scl_pin, sda_pin);
    assert!(false);
}

// Number of times to poll a flag before giving up. A poll takes at least 10 CPU
// cycles, so this is over 10 ms at 168 MHz; one byte takes 90 us at 100 kHz.
// Counting polls means this also works before the timer is started.
#[cfg(feature = "stm32f405")]
const MAX_POLLS: u32 = 200_000;

/// Initializes I2C1 as a 100 kHz master. The bus needs external pull-ups.
#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn init1(scl_pin: gpio::Pin, sda_pin: gpio::Pin) {
    assert!(scl_pin.0 == gpio::GPIOB);
    assert!(sda_pin.0 == gpio::GPIOB);
    assert!(scl_pin.1 == 6);
    assert!(sda_pin.1 == 7);

    // enable clock for I2C1, and read back so it is running before use
    cpu::write!(RCC.apb1enr[I2C1EN;1], 0b1);
    let _ = cpu::read!(RCC.apb1enr);

    // set up pins - see table 9 "Alternate function mapping" of the datasheet
    scl_pin.alt_fun_open_drain(4, true); // AF4 for PB6 is I2C1_SCL
    sda_pin.alt_fun_open_drain(4, true); // AF4 for PB7 is I2C1_SDA

    setup1();
}

// Resets the I2C1 peripheral and sets up its timing. Also used to recover after
// a failed transfer, as the reset releases the bus and clears a stuck BUSY flag.
#[cfg(feature = "stm32f405")]
fn setup1() {
    cpu::write!(RCC.apb1rstr[I2C1RST;1], 0b1);
    cpu::write!(RCC.apb1rstr[I2C1RST;1], 0b0);

    // I2C1 is on APB1 bus, which is 42 MHz
    let apb_freq: u32 = 42_000_000;
    let i2c_freq: u32 = 100_000;
    let apb_mhz: u32 = apb_freq / 1_000_000;

    // CCR and TRISE can only be written while the peripheral is disabled
    cpu::write!(I2C1.cr2[FREQ;6], apb_mhz);
    // standard mode: SCL is high for CCR clocks and low for CCR clocks
    cpu::write!(I2C1.ccr, apb_freq / (2 * i2c_freq));
    // standard mode allows a 1000 ns rise time, in APB clocks plus one
    cpu::write!(I2C1.trise, apb_mhz + 1);

    cpu::write!(I2C1.cr1[PE;1], 0b1); // enable I2C
}

/// Writes `data` to the device at `addr`.
///
/// With empty `data` only the address is sent, which checks if the device is
/// present and ready.
#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn write1(addr: u8, data: &[u8]) -> Result<(), Error> {
    assert!(addr & 1 == 0);

    let mut result = wait1_idle();
    if result.is_ok() {
        result = send1(addr, data);
    }
    if result.is_ok() {
        stop1();
    }
    recover1(result)
}

/// Fills `data` with bytes read from the device at `addr`.
#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn read1(addr: u8, data: &mut [u8]) -> Result<(), Error> {
    assert!(addr & 1 == 0);
    assert!(!data.is_empty());

    let mut result = wait1_idle();
    if result.is_ok() {
        result = receive1(addr, data);
    }
    recover1(result)
}

/// Writes `out` to the device at `addr`, then fills `data` with bytes read from
/// it, using a repeated start so the bus is not released in between.
#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn write_read1(addr: u8, out: &[u8], data: &mut [u8]) -> Result<(), Error> {
    assert!(addr & 1 == 0);
    assert!(!out.is_empty());
    assert!(!data.is_empty());

    let mut result = wait1_idle();
    if result.is_ok() {
        result = send1(addr, out);
    }
    if result.is_ok() {
        result = receive1(addr, data);
    }
    recover1(result)
}

// Waits for the previous stop to finish and the bus to be free. CR1 must not be
// written while a stop is pending.
#[cfg(feature = "stm32f405")]
fn wait1_idle() -> Result<(), Error> {
    for _ in 0..MAX_POLLS {
        if cpu::read!(I2C1.cr1[STOP;1]) == 0 && cpu::read!(I2C1.sr2[BUSY;1]) == 0 {
            return Ok(());
        }
    }
    Err(Error::Timeout)
}

// Waits for the SR1 flag at bit position `flag`, or for an error.
#[cfg(feature = "stm32f405")]
fn wait1_flag(flag: u8) -> Result<(), Error> {
    for _ in 0..MAX_POLLS {
        let sr1 = cpu::read!(I2C1.sr1);
        if sr1 & (1 << I2C1::sr1::AF) != 0 {
            return Err(Error::Nack);
        }
        if sr1 & ((1 << I2C1::sr1::BERR) | (1 << I2C1::sr1::ARLO)) != 0 {
            return Err(Error::Bus);
        }
        if sr1 & (1 << flag) != 0 {
            return Ok(());
        }
    }
    Err(Error::Timeout)
}

// Sends a start (or repeated start) and the address byte. On return the ADDR
// flag is still set, which holds the bus until clear1_addr is called.
#[cfg(feature = "stm32f405")]
fn start1(addr_byte: u8) -> Result<(), Error> {
    cpu::write!(I2C1.cr1[START;1], 0b1);
    wait1_flag(I2C1::sr1::SB)?;
    cpu::write!(I2C1.dr, addr_byte as u32);
    wait1_flag(I2C1::sr1::ADDR)
}

// ADDR is cleared by reading SR1, done in wait1_flag, and then SR2.
#[cfg(feature = "stm32f405")]
fn clear1_addr() {
    let _ = cpu::read!(I2C1.sr2);
}

#[cfg(feature = "stm32f405")]
fn stop1() {
    cpu::write!(I2C1.cr1[STOP;1], 0b1);
}

#[cfg(feature = "stm32f405")]
fn read1_dr() -> u8 {
    cpu::read!(I2C1.dr[DR;8]) as u8
}

// Sends the address and data, and returns once the last byte is acknowledged.
// Does not send a stop.
#[cfg(feature = "stm32f405")]
fn send1(addr: u8, data: &[u8]) -> Result<(), Error> {
    start1(addr)?;
    clear1_addr();

    for &d in data {
        wait1_flag(I2C1::sr1::TxE)?;
        cpu::write!(I2C1.dr, d as u32);
    }

    if !data.is_empty() {
        wait1_flag(I2C1::sr1::BTF)?;
    }
    Ok(())
}

// Sends the address, reads the data and sends a stop.
//
// The last byte must be answered with a NACK, and the hardware receives one byte
// ahead of the software, so the end of the transfer has to be set up early. The
// steps for 1, 2 and more bytes are from "Master receiver" in the I2C chapter of
// the RM0090 Reference Manual.
#[cfg(feature = "stm32f405")]
fn receive1(addr: u8, data: &mut [u8]) -> Result<(), Error> {
    let len = data.len();

    // POS makes the ACK bit apply to the next byte instead of the current one
    cpu::write!(I2C1.cr1[POS;1], (len == 2) as u32);
    cpu::write!(I2C1.cr1[ACK;1], (len > 1) as u32);

    start1(addr | 1)?;
    clear1_addr();

    if len == 1 {
        stop1();
        wait1_flag(I2C1::sr1::RxNE)?;
        data[0] = read1_dr();
        return Ok(());
    }

    if len == 2 {
        cpu::write!(I2C1.cr1[ACK;1], 0b0);
    } else {
        for d in &mut data[..len - 3] {
            wait1_flag(I2C1::sr1::RxNE)?;
            *d = read1_dr();
        }

        // Three bytes left. BTF means two of them have arrived and the clock is
        // held low, so there is time to set up the NACK for the last one.
        wait1_flag(I2C1::sr1::BTF)?;
        cpu::write!(I2C1.cr1[ACK;1], 0b0);
        data[len - 3] = read1_dr();
    }

    // The last two bytes have arrived and the clock is held low
    wait1_flag(I2C1::sr1::BTF)?;
    stop1();
    data[len - 2] = read1_dr();
    data[len - 1] = read1_dr();
    Ok(())
}

// Leaves the bus ready for the next transfer if this one failed.
#[cfg(feature = "stm32f405")]
fn recover1(result: Result<(), Error>) -> Result<(), Error> {
    match result {
        Ok(()) => {}
        Err(Error::Nack) => {
            stop1();
            // error flags are cleared by writing 0, writing 1 has no effect
            cpu::write!(I2C1.sr1, !(1 << I2C1::sr1::AF));
        }
        Err(Error::Bus) | Err(Error::Timeout) => setup1(),
    }
    result
}
