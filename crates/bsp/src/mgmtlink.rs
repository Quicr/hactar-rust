//! # MgmtLink Module
//!
//! Placeholder for the serial port to the MGMT CPU. It shares USART1 with the console, so
//! `BSP::init` sets it up, using `CONSOLE_BAUD`. `hal::uart` sends and receives the bytes,
//! and the MgmtLink task encodes and decodes the messages. See "Serial Links to NET and
//! MGMT" in Architecture.md.

extern crate hal;

#[cfg(feature = "std")]
extern crate std;

pub struct MgmtLink {}

impl crate::mgmtlink::MgmtLink {
    #[inline(never)]
    pub fn new() -> Self {
        crate::mgmtlink::MgmtLink {}
    }

    #[inline(never)]
    pub fn init(&self) {}
}
