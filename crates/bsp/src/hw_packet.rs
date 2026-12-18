//! This module contains the definiton of the bucket container for the data that will be sent
//! over the wire between UI<->NET and UI<->MGMT

#[cfg(feature = "std")]
extern crate std;

pub const MAX_PACKET_LENGTH: usize = 1024;

pub const SYNC_WORD: [u8; 4] = (0x4B4E494C as u32).to_le_bytes();
pub struct HwPacket {
    packet_type: u16,
    length: u32,
    value: [u8; MAX_PACKET_LENGTH],
}
