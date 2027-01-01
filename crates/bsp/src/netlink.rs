//! # NetLink Module
//!
//! Sets up the serial port to the NET CPU: USART2, with the pins and baud rate from
//! `board::info`. `hal::uart` sends and receives the bytes, and the NetLink task encodes
//! and decodes the messages. See "Serial Links to NET and MGMT" in Architecture.md.

extern crate hal;

use crate::board;
use hal::uart;

#[cfg(feature = "std")]
extern crate std;

pub struct NetLink {}

impl crate::netlink::NetLink {
    #[inline(never)]
    pub fn new() -> Self {
        crate::netlink::NetLink {}
    }

    /// Sets up USART2, which is connected to the NET CPU. Call after `hal::init`.
    #[inline(never)]
    pub fn init(&self) {
        if board::info::HAS_NET {
            uart::init2(
                board::info::NET_BAUD,
                board::info::NET_TX,
                board::info::NET_RX,
            );
        }
    }
}
