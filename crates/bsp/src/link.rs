//! # Link Module
//!
//! This module provides functionality for sending and receiving messages to the NET CPU.

extern crate hal;
use hal::clock;

use crate::board;
use crate::console;
use crate::console::Print;
use crate::hw_packet;
use crate::ring;
use crate::ui_net_protocol;

#[cfg(feature = "std")]
extern crate std;

const RX_BUFF_LEN: usize = 1024;
static mut RX_BUFF: [u8; RX_BUFF_LEN] = [0; RX_BUFF_LEN];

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

pub struct Link {
    rx_ring: ring::Ring,
}

impl crate::link::Link {
    #[inline(never)]
    pub fn new() -> Self {
        let unsafe_rx_ring: ring::Ring =
            unsafe { ring::Ring::new(RX_BUFF.as_mut_ptr(), RX_BUFF_LEN) };

        crate::link::Link {
            rx_ring: unsafe_rx_ring,
        }
    }

    #[inline(never)]
    pub fn init(&mut self) {
        if board::info::HAS_NET {
            hal::uart::init2(
                clock::apb1_frequency(board::info::CLOCK_HSE_FREQ),
                board::info::NET_BAUD,
                board::info::NET_TX,
                board::info::NET_RX,
            );

            hal::uart::dma_rx_uart2_init();
            unsafe {
                hal::uart::read2_dma(
                    RX_BUFF.as_mut_ptr(),
                    RX_BUFF_LEN,
                    Some(Self::rx_callback),
                    self as *mut Link as *mut (),
                );
            }
        }
    }

    unsafe fn rx_callback(usr_data: *mut (), remaining: usize) {
        let link = unsafe { &mut *usr_data.cast::<Link>() };

        link.rx_ring.adv_write_head(remaining);
    }

    /// Queue a message to be sent to NET CPU
    pub fn send(&self, _message: LinkMessage) {
        // Send a message
        // let mut packet = Packet {
        //     packet_type: UiToNet::Ping as u16,
        //     length: 0,
        //     value: [0; MAX_PACKET_LENGTH],
        // };

        // This is a test
        if false {
            for w in hw_packet::SYNC_WORD {
                hal::uart::write2(w);
            }

            hal::uart::write2_bytes(&(ui_net_protocol::UiToNet::Media as u16).to_le_bytes());

            let msg = b"Hello from hactar-rust";

            let len = msg.len() + 6;

            hal::uart::write2_bytes(&len.to_le_bytes());

            hal::uart::write2(ui_net_protocol::ChannelId::Chat as u8);

            hal::uart::write2(ui_net_protocol::MessageType::Chat as u8);

            hal::uart::write2_bytes(&(msg.len() as u32).to_le_bytes());

            hal::uart::write2_bytes(msg);
        }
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
