//! # MgmtLink Module
//!
//! Placeholder for the link to the MGMT CPU. The messages are sent and received by
//! the MgmtLink task.
//!
//! This is weird in that the UART is shared with console
//!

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
