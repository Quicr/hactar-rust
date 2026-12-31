//! # NetLink Module
//!
//! This module sets up the link to the NET CPU. The messages are sent and received by the
//! NetLink task.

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
