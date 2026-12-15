//! # Link Module
//!
//! This module provides functionality for sending and receiving messages to the NET CPU.

extern crate hal;
use crate::board;
use crate::console;
use crate::console::Print;

#[cfg(feature = "std")]
extern crate std;

#[repr(u16)]
pub enum UiToNet {
    Ping = 0x0060,
    CircularPing,
    Media,
}

pub enum NetToUi {
    CircularPing = 0x0070,
    AudioFrame,
    WifiStatus,
    MoqStatus,
}

// TODO remove - this is a compatibility layer
pub enum ChannelId {
    Ptt = 0,
    PttAi,
    Chat,
    ChatAi,
    Count,
}

pub enum MessageType {
    Media = 1,
    AIRequest,
    AIResponse,
    Chat,
}

const SYNC_WORD: [u8; 4] = (0x4B4E494C as u32).to_le_bytes();

/// Enum representing different types of Link messages.
pub enum LinkMessage {
    None,
    OutMoqObject {
        object_id: u32,
        group_id: u32,
        key_id: u32,
        track_alias: u128,

        enc_data_len: u32,
        enc_data: [u32; 64],
    },
    InMoqObject {
        object_id: u32,
        group_id: u32,
        key_id: u32,
        track_alias: u128,

        enc_data_len: u32,
        enc_data: [u32; 64],
    },
    FetchMoqObject {
        object_id: u32,
        group_id: u32,
        track_id: u128,
    },
    SubMoqObject {
        track_alias: u128,
    },
}

const MAX_PACKET_LENGTH: usize = 1024;
pub struct Packet {
    packet_type: u16,
    length: u32,
    value: [u8; MAX_PACKET_LENGTH],
}

pub struct Link {}

impl crate::link::Link {
    #[inline(never)]
    pub fn new() -> Self {
        crate::link::Link {}
    }

    #[inline(never)]
    pub fn init(&self) {
        if board::info::HAS_NET {
            hal::uart::init2(
                board::info::NET_BAUD,
                board::info::NET_TX,
                board::info::NET_RX,
            );
        }
    }

    // packet.type = static_cast<uint16_t>(ui_net_link::UiToNet::AudioFrame);
    // packet.payload[offset] = static_cast<uint8_t>(ui_net_link::Channel_Id::Chat);
    // offset += sizeof(uint8_t);
    //
    // packet.payload[offset] = static_cast<uint8_t>(ui_net_link::MessageType::Chat);
    // offset += sizeof(uint8_t);
    //
    // memcpy(packet.payload.data() + offset, &text_len, sizeof(uint32_t));
    // offset += sizeof(uint32_t);
    //
    // packet.length = offset + text_len;
    //

    /// Queue a message to be sent to NET CPU
    pub fn send(&self, _message: LinkMessage) {
        // Send a message
        // let mut packet = Packet {
        //     packet_type: UiToNet::Ping as u16,
        //     length: 0,
        //     value: [0; MAX_PACKET_LENGTH],
        // };
        for w in SYNC_WORD {
            hal::uart::write2(w);
        }

        hal::uart::write2_bytes(&(UiToNet::Media as u16).to_le_bytes());

        let msg = b"Hello from hactar-rust";

        let len = msg.len() + 6;

        hal::uart::write2_bytes(&len.to_le_bytes());

        hal::uart::write2(ChannelId::Chat as u8);

        hal::uart::write2(MessageType::Chat as u8);

        hal::uart::write2_bytes(&(msg.len() as u32).to_le_bytes());

        hal::uart::write2_bytes(msg);
    }

    // Check if there is a message from NET CPU and if so return it.
    // If there is no message, return None.
    pub fn receive(&self) -> LinkMessage {
        loop {
            match hal::uart::read2(100000) {
                Ok(byte) => {
                    [byte].print_console();
                }
                Err(_) => {
                    b"uart2 timedout".print_console();
                    break;
                }
            }
        }

        LinkMessage::None
    }
}
