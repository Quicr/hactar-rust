//! # MgmtLink Module
//!
//! This module provides functionality for sending and receiving messages to the MGMT CPU.

extern crate hal;

#[cfg(feature = "std")]
extern crate std;

/// Enum representing different types of MgmtLink messages.
pub enum MgmtLinkMessage {
    None,
    /// MGMT CPU is checking that the UI CPU is alive. Answer with `OutPong`.
    InPing,
    /// Battery charge as a number between 0 and 100.
    InBatteryLevel {
        percent: u8,
    },
    /// USB power was connected (`true`) or removed (`false`).
    InUsbConnected {
        connected: bool,
    },
    /// Reply to `InPing`.
    OutPong,
}

pub struct MgmtLink {}

impl crate::mgmtlink::MgmtLink {
    #[inline(never)]
    pub fn new() -> Self {
        crate::mgmtlink::MgmtLink {}
    }

    #[inline(never)]
    pub fn init(&self) {}

    /// Queue a message to be sent to MGMT CPU
    pub fn send(&self, _message: MgmtLinkMessage) {
        // TODO send the message. The UART to the MGMT CPU is shared with the
        // console, so packets must not be mixed into the middle of a log line.
    }

    /// Check if there is a message from MGMT CPU and if so return it.
    /// If there is no message, return `MgmtLinkMessage::None`.
    pub fn receive(&self) -> MgmtLinkMessage {
        // TODO read messages from the UART
        MgmtLinkMessage::None
    }
}
