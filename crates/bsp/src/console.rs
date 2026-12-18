//! # Console Module
//!
//! This module provides functionality for printing debug information to the console.
//!
//! ## Traits
//!
//! - `Print`: A trait for printing data to the console.
//! Implemented for various data types such as `[u8]`, and `u64`
//!
//! ## Example
//!
//! ```rust
//!  use bsp::BSP;
//!  use bsp::console::Print;
//!  let mut bsp = BSP::new();
//!  bsp.init();
//!
//!  let message: &[u8] = b"Hello, world!";
//!  message.print_console();
//!
//!  let number: u64 = 42;
//!  number.print_console();
//! ```

extern crate hal;

use hal::{spi::write1, uart};

#[cfg(feature = "std")]
extern crate std;

pub struct Console {}

impl Console {
    #[inline(never)]
    pub fn new() -> Self {
        Console {}
    }

    #[inline(never)]
    pub fn init(&self) {}
}

pub trait Print {
    fn print_console(&self);
}

impl Print for [u8] {
    /// Prints a slice of `u8` to the console.
    fn print_console(&self) {
        let s = self;

        if cfg!(feature = "std") {
            #[cfg(feature = "std")]
            for c in s {
                std::print!("{}", *c as char);
            }
            return;
        }

        // TODO, this should be more dynamic but the ctl requires a sync word in front
        const SYNC_WORD: [u8; 4] = (0x4B4E494C as u32).to_le_bytes();
        for s in SYNC_WORD {
            uart::write1(s);
        }

        const UI_TO_CTL_LOGS: [u8; 2] = (0x0037 as u16).to_le_bytes();
        for t in UI_TO_CTL_LOGS {
            uart::write1(t);
        }

        let len: [u8; 4] = (s.len() as u32).to_le_bytes();
        for l in len {
            uart::write1(l);
        }

        for c in s {
            uart::write1(*c);
        }
    }
}

impl Print for u64 {
    /// Prints a `u64` to the console.
    fn print_console(&self) {
        let v = *self;
        let mut num = v;
        let mut buffer = [0u8; 20]; // u64 max is 20 digits
        let mut len: usize = 0;

        if num == 0 {
            buffer[len] = b'0';
            len += 1;
        } else {
            while num > 0 {
                buffer[len] = (num % 10) as u8 + b'0';
                num /= 10;
                len += 1;
            }
        }

        let slice = &mut buffer[0..len];
        slice.reverse();

        slice.print_console();
    }
}

impl Print for bool {
    /// Prints a `bool` to the console.
    fn print_console(&self) {
        if *self {
            b"true".print_console();
        } else {
            b"false".print_console();
        }
    }
}

impl Print for u32 {
    /// Prints a `u32` to the console.
    fn print_console(&self) {
        let v = *self as u64;
        v.print_console();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_print_console_u8_slice() {
        let message: &[u8] = b"OK";
        message.print_console();
    }

    #[test]
    fn test_print_console_u64() {
        let number: u64 = 42;
        number.print_console();
    }

    #[test]
    fn test_print_console_bool() {
        let value_true: bool = true;
        value_true.print_console();

        let value_false: bool = false;
        value_false.print_console();
    }

    #[test]
    fn test_num_digits() {
        assert_eq!(num_digits(0), 1);
        assert_eq!(num_digits(9), 1);
        assert_eq!(num_digits(10), 2);
        assert_eq!(num_digits(99), 2);
        assert_eq!(num_digits(100), 3);
        assert_eq!(num_digits(u32::MAX), 10);
    }

    #[test]
    fn test_print_console_u32() {
        let number: u32 = 123;
        number.print_console();
    }
}

/// Prints spaces to the console to pad the given value to the specified width.
///
/// # Arguments
///
/// * `v` - The value to be printed.
/// * `pad` - The total width to pad the value to.
pub fn print_pad(v: u32, pad: u32) {
    let digits = num_digits(v);

    // Calculate the number of spaces needed for padding
    if pad > digits {
        let mut spaces = pad - digits;

        // Print the padding to the console
        while spaces > 0 {
            spaces -= 1;
            b" ".print_console();
        }
    }
}

/// Returns how many decimal digits `v` takes to print (0 prints as "0", one digit).
fn num_digits(v: u32) -> u32 {
    let mut digits = 1;
    let mut rest = v / 10;
    while rest > 0 {
        digits += 1;
        rest /= 10;
    }
    digits
}
