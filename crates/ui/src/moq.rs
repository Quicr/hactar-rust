//! # MoQ Module
//!
//! The format of the messages to and from the NET CPU about MoQ, using the terminology of
//! [MOQT](https://datatracker.ietf.org/doc/draft-ietf-moq-transport/) and
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/).
//!
//! The messages are in `Msg`. `netlink_task` encodes the ones to NET, and uses `decode` for the
//! ones from NET. See "Serial Links to NET and MGMT" in Architecture.md.
//!
//! `MoqSetupChannel` gives a full track name a channel id. After that, the channel id
//! is used as shorthand for the full track name in all the other messages.
//!
//! ## Format
//!
//! Each message is a TLV on the serial link: the sync word, a 16 bit tag, a 32 bit length
//! and then the value. All integers are big endian. A whole message is at most
//! `MAX_MESSAGE_SIZE` bytes, see `netlink_task`.
//!
//! | Message            | Direction | Tag  | Value                                                 |
//! |--------------------|-----------|------|-------------------------------------------------------|
//! | `MoqSetupChannel`  | UI to NET | 0x64 | see below                                             |
//! | `MoqPublishObject` | UI to NET | 0x65 | channel id, group id, object id, payload              |
//! | `MoqGetObject`     | UI to NET | 0x66 | channel id, group id, object id                       |
//! | `MoqRelayStatus`   | NET to UI | 0x73 | 1 byte, 0 or 1, see `netlink_task`                    |
//! | `MoqChannelStatus` | NET to UI | 0x74 | channel id, state (1 byte, see `MoqChannelState`)     |
//! | `MoqGotObject`     | NET to UI | 0x75 | channel id, group id, object id                       |
//! | `MoqObject`        | NET to UI | 0x76 | channel id, group id, object id, payload              |
//!
//! A channel id is 2 bytes, and a group id or object id is 8 bytes. A payload is the rest
//! of the value, from 0 to `MAX_PAYLOAD_SIZE` bytes.
//!
//! Value of `MoqSetupChannel`:
//!
//! | Field                            | Size             |
//! |----------------------------------|------------------|
//! | channel id                       | 2                |
//! | channel type (`MoqChannelType`)  | 1                |
//! | number of track namespace fields | 1                |
//! | each field: length, then bytes   | 2, then 1 to 16  |
//! | track name: length, then bytes   | 2, then 0 to 32  |
//!
//! For `SubscribeTracks` the track name is empty, as the namespace says which tracks are
//! wanted. For the other channel types it is not empty.
//!
//! NET answers `MoqSetupChannel` with `MoqChannelStatus`.

use crate::msg::Msg;
use crate::tasks::netlink_task::{
    MAX_VALUE_SIZE, TAG_MOQ_CHANNEL_STATUS, TAG_MOQ_GOT_OBJECT, TAG_MOQ_OBJECT,
};
use nstd::vec::Vec;

/// The most fields in a track namespace. MOQT allows 32, but MOCHA chat uses 7. With more than
/// this, `MoqSetupChannel` would make every `Msg` bigger.
pub const MAX_NAMESPACE_FIELDS: usize = 7;

/// The most bytes in each field of a track namespace.
pub const MAX_NAMESPACE_FIELD_SIZE: usize = 16;

/// The most bytes in a track name.
pub const MAX_TRACK_NAME_SIZE: usize = 32;

/// The most bytes in the payload of an object. This is all that fits in a message after the object
/// address.
///
/// TODO NET drops objects with more than 200 bytes, until its limit is changed too
pub const MAX_PAYLOAD_SIZE: usize = 227;

/// Size of a channel id, group id and object id
pub const OBJECT_ID_SIZE: usize = 2 + 8 + 8;

// The longest full track name and the longest payload have to fit in a message
const _: () = assert!(
    2 + 1 + 1 + MAX_NAMESPACE_FIELDS * (2 + MAX_NAMESPACE_FIELD_SIZE) + 2 + MAX_TRACK_NAME_SIZE
        <= MAX_VALUE_SIZE
);
const _: () = assert!(OBJECT_ID_SIZE + MAX_PAYLOAD_SIZE <= MAX_VALUE_SIZE);

/// What a channel is used for, as sent to NET in `MoqSetupChannel`.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum MoqChannelType {
    /// Publishes objects on one track
    Publish = 0,
    /// Subscribes to one track
    Subscribe = 1,
    /// Subscribes to all the tracks in a namespace. There is no track name.
    SubscribeTracks = 2,
}

/// The state of a channel, as reported by NET in `MoqChannelStatus`.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum MoqChannelState {
    Unused = 0,
    Pending = 1,
    Ready = 2,
    Error = 3,
}

impl MoqChannelState {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Unused),
            1 => Some(Self::Pending),
            2 => Some(Self::Ready),
            3 => Some(Self::Error),
            _ => None,
        }
    }
}

/// Decodes the value of `MoqChannelStatus`, `MoqGotObject` or `MoqObject` from NET.
///
/// Returns `None` if it is not valid. This does not panic, as the bytes come from
/// outside of this CPU.
pub fn decode(tag: u16, value: &[u8]) -> Option<Msg> {
    if tag == TAG_MOQ_CHANNEL_STATUS {
        let &[c0, c1, state] = value else {
            return None;
        };
        return Some(Msg::MoqChannelStatus {
            channel_id: u16::from_be_bytes([c0, c1]),
            state: MoqChannelState::from_u8(state)?,
        });
    }

    let (channel_id, value) = value.split_first_chunk()?;
    let (group_id, value) = value.split_first_chunk()?;
    let (object_id, bytes) = value.split_first_chunk()?;
    let channel_id = u16::from_be_bytes(*channel_id);
    let group_id = u64::from_be_bytes(*group_id);
    let object_id = u64::from_be_bytes(*object_id);

    match tag {
        TAG_MOQ_GOT_OBJECT if bytes.is_empty() => Some(Msg::MoqGotObject {
            channel_id,
            group_id,
            object_id,
        }),
        TAG_MOQ_OBJECT if bytes.len() <= MAX_PAYLOAD_SIZE => {
            let mut payload = Vec::new(0);
            for byte in bytes {
                payload.push(*byte);
            }
            Some(Msg::MoqObject {
                channel_id,
                group_id,
                object_id,
                payload,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    /// Channel 0x0102, and a group id and object id where every byte is different
    const ID: &[u8; 18] =
        b"\x01\x02\x11\x12\x13\x14\x15\x16\x17\x18\x21\x22\x23\x24\x25\x26\x27\x28";
    const GROUP: u64 = 0x1112131415161718;
    const OBJECT: u64 = 0x2122232425262728;

    #[test]
    fn test_decode_channel_status() {
        let states = [
            MoqChannelState::Unused,
            MoqChannelState::Pending,
            MoqChannelState::Ready,
            MoqChannelState::Error,
        ];
        for (value, state) in states.into_iter().enumerate() {
            let expected = Msg::MoqChannelStatus {
                channel_id: 0x0102,
                state,
            };
            assert!(decode(0x74, &[1, 2, value as u8]) == Some(expected));
        }
        assert!(decode(0x74, &[1, 2, 4]).is_none());
        assert!(decode(0x74, &[1, 2]).is_none());
        assert!(decode(0x74, &[1, 2, 0, 0]).is_none());
        assert!(decode(0x74, &[]).is_none());
    }

    #[test]
    fn test_decode_got_object() {
        let expected = Msg::MoqGotObject {
            channel_id: 0x0102,
            group_id: GROUP,
            object_id: OBJECT,
        };
        assert!(decode(0x75, ID) == Some(expected));
        for size in 0..ID.len() {
            assert!(decode(0x75, &ID[..size]).is_none());
        }
        assert!(decode(0x75, &[0; 19]).is_none());
    }

    #[test]
    fn test_decode_object() {
        // no payload, some payload and the longest payload
        for size in [0, 2, MAX_PAYLOAD_SIZE] {
            let bytes = std::vec![b'p'; size];
            let Some(Msg::MoqObject {
                channel_id,
                group_id,
                object_id,
                payload,
            }) = decode(0x76, &[&ID[..], &bytes].concat())
            else {
                panic!("no object");
            };
            assert_eq!((channel_id, group_id, object_id), (0x0102, GROUP, OBJECT));
            assert_eq!(payload.data[..payload.len()], bytes);
        }
        assert!(decode(0x76, &[0; 18 + MAX_PAYLOAD_SIZE + 1]).is_none());
        for size in 0..ID.len() {
            assert!(decode(0x76, &ID[..size]).is_none());
        }
        // not a tag this handles
        assert!(decode(0x77, ID).is_none());
    }
}
