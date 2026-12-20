//! This module contains the definiton of the ui_to_net protocol type enumberation, which
//! represent the types of over the wire data is sent.

#[cfg(feature = "std")]
extern crate std;

#[derive(Copy, Clone, PartialEq, Eq)]
#[repr(u16)]
pub enum UiToNet {
    Ping = 0x0060,
    CircularPing,
    Media,
}

#[derive(Copy, Clone, PartialEq, Eq)]
#[repr(u16)]
pub enum NetToUi {
    CircularPing = 0x0070,
    AudioFrame,
    WifiStatus,
    MoqStatus,
}

#[derive(Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum ChannelId {
    Ptt = 0,
    PttAi,
    Chat,
    ChatAi,
    Count,
}

#[derive(Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageType {
    Media = 1,
    AIRequest,
    AIResponse,
    Chat,
}
