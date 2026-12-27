//! # MoQ Module
//!
//! Messages to and from the NET CPU about MoQ, using the terminology of
//! [MOQT](https://datatracker.ietf.org/doc/draft-ietf-moq-transport/) and
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/).
//!
//! `MoqSetupChannel` gives a full track name a channel id. After that, the channel id
//! is used as shorthand for the full track name in all the other messages.
//!
//! ## Format
//!
//! Each message is a TLV on the serial link: the sync word, a 16 bit tag, a 32 bit length
//! and then the value. All integers are big endian. A whole message is at most
//! `MAX_MESSAGE_SIZE` bytes.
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
//! | number of track namespace fields | 1                |
//! | each field: length, then bytes   | 2, then 1 to 16  |
//! | track name: length, then bytes   | 2, then 1 to 32  |
//!
//! NET does not reply to `MoqSetupChannel`.

// TODO remove when a task sends these messages
#![allow(dead_code)]

use crate::msg::Msg;
use crate::tasks::netlink_task::SYNC_WORD;
use hal::uart;
use nstd::vec::Vec;

/// Tags of the TLVs sent to NET. 0x62 and 0x63 are used by other firmware for this link.
const TAG_MOQ_SETUP_CHANNEL: u16 = 0x64;
const TAG_MOQ_PUBLISH_OBJECT: u16 = 0x65;
const TAG_MOQ_GET_OBJECT: u16 = 0x66;

/// Tags of the TLVs from NET.
pub const TAG_MOQ_CHANNEL_STATUS: u16 = 0x74;
pub const TAG_MOQ_GOT_OBJECT: u16 = 0x75;
pub const TAG_MOQ_OBJECT: u16 = 0x76;

/// The most bytes in a whole message, including the sync word, tag and length.
pub const MAX_MESSAGE_SIZE: usize = 255;

/// Size of the sync word, tag and length
const HEADER_SIZE: usize = 4 + 2 + 4;

/// The most bytes in the value of a message.
pub const MAX_VALUE_SIZE: usize = MAX_MESSAGE_SIZE - HEADER_SIZE;

/// The most fields in a track namespace. MOQT allows 32.
pub const MAX_NAMESPACE_FIELDS: usize = 10;

/// The most bytes in each field of a track namespace.
pub const MAX_NAMESPACE_FIELD_SIZE: usize = 16;

/// The most bytes in a track name.
pub const MAX_TRACK_NAME_SIZE: usize = 32;

/// The most bytes in the payload of an object.
pub const MAX_PAYLOAD_SIZE: usize = 200;

/// Size of a channel id, group id and object id
const OBJECT_ID_SIZE: usize = 2 + 8 + 8;

// The longest full track name and the longest payload have to fit in a message
const _: () = assert!(
    2 + 1 + MAX_NAMESPACE_FIELDS * (2 + MAX_NAMESPACE_FIELD_SIZE) + 2 + MAX_TRACK_NAME_SIZE
        <= MAX_VALUE_SIZE
);
const _: () = assert!(OBJECT_ID_SIZE + MAX_PAYLOAD_SIZE <= MAX_VALUE_SIZE);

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

/// A track namespace and a track name, which together identify a track.
/// The sizes are checked by `new`, so this always fits in a message.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct FullTrackName<'a> {
    namespace: &'a [&'a [u8]],
    name: &'a [u8],
}

impl<'a> FullTrackName<'a> {
    /// `namespace` has the track namespace fields in order. MOQT allows it to have no
    /// fields, but does not allow a field or the track name to be empty.
    ///
    /// Panics if there are too many fields, or if a field or the track name has a bad size.
    pub fn new(namespace: &'a [&'a [u8]], name: &'a [u8]) -> Self {
        assert!(
            namespace.len() <= MAX_NAMESPACE_FIELDS,
            "too many track namespace fields"
        );
        for field in namespace {
            assert!(!field.is_empty(), "empty track namespace field");
            assert!(
                field.len() <= MAX_NAMESPACE_FIELD_SIZE,
                "track namespace field too long"
            );
        }
        assert!(!name.is_empty(), "empty track name");
        assert!(name.len() <= MAX_TRACK_NAME_SIZE, "track name too long");
        FullTrackName { namespace, name }
    }
}

/// Tells NET which full track name a channel id stands for. Send this before any
/// other message that uses the channel id. NET does not reply to this.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct MoqSetupChannel<'a> {
    channel_id: u16,
    track: FullTrackName<'a>,
}

impl<'a> MoqSetupChannel<'a> {
    pub fn new(channel_id: u16, track: FullTrackName<'a>) -> Self {
        MoqSetupChannel { channel_id, track }
    }

    /// Sends this message to the NET CPU. Do not call this from an interrupt handler.
    pub fn send(&self) {
        self.write(&mut uart::write2);
    }

    fn write(&self, out: &mut impl FnMut(u8)) {
        let FullTrackName { namespace, name } = self.track;
        let fields_size: usize = namespace.iter().map(|field| 2 + field.len()).sum();

        write_header(
            out,
            TAG_MOQ_SETUP_CHANNEL,
            2 + 1 + fields_size + 2 + name.len(),
        );
        write_bytes(out, &self.channel_id.to_be_bytes());
        // FullTrackName::new checked that the casts here can not lose anything
        write_bytes(out, &[namespace.len() as u8]);
        for part in namespace.iter().chain([&name]) {
            write_bytes(out, &(part.len() as u16).to_be_bytes());
            write_bytes(out, part);
        }
    }
}

/// Asks NET to publish one object on the track that `channel_id` was set up for.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct MoqPublishObject<'a> {
    channel_id: u16,
    group_id: u64,
    object_id: u64,
    payload: &'a [u8],
}

impl<'a> MoqPublishObject<'a> {
    /// Panics if the payload is longer than `MAX_PAYLOAD_SIZE`.
    pub fn new(channel_id: u16, group_id: u64, object_id: u64, payload: &'a [u8]) -> Self {
        assert!(payload.len() <= MAX_PAYLOAD_SIZE, "payload too long");
        MoqPublishObject {
            channel_id,
            group_id,
            object_id,
            payload,
        }
    }

    /// Sends this message to the NET CPU. Do not call this from an interrupt handler.
    pub fn send(&self) {
        self.write(&mut uart::write2);
    }

    fn write(&self, out: &mut impl FnMut(u8)) {
        let value_size = OBJECT_ID_SIZE + self.payload.len();
        write_header(out, TAG_MOQ_PUBLISH_OBJECT, value_size);
        write_object_id(out, self.channel_id, self.group_id, self.object_id);
        write_bytes(out, self.payload);
    }
}

/// Asks NET for one object of the track that `channel_id` was set up for.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct MoqGetObject {
    channel_id: u16,
    group_id: u64,
    object_id: u64,
}

impl MoqGetObject {
    pub fn new(channel_id: u16, group_id: u64, object_id: u64) -> Self {
        MoqGetObject {
            channel_id,
            group_id,
            object_id,
        }
    }

    /// Sends this message to the NET CPU. Do not call this from an interrupt handler.
    pub fn send(&self) {
        self.write(&mut uart::write2);
    }

    fn write(&self, out: &mut impl FnMut(u8)) {
        write_header(out, TAG_MOQ_GET_OBJECT, OBJECT_ID_SIZE);
        write_object_id(out, self.channel_id, self.group_id, self.object_id);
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

/// Writes the start of a TLV: sync word, tag and length of the value.
fn write_header(out: &mut impl FnMut(u8), tag: u16, value_size: usize) {
    write_bytes(out, &SYNC_WORD);
    write_bytes(out, &tag.to_be_bytes());
    write_bytes(out, &(value_size as u32).to_be_bytes());
}

fn write_object_id(out: &mut impl FnMut(u8), channel_id: u16, group_id: u64, object_id: u64) {
    write_bytes(out, &channel_id.to_be_bytes());
    write_bytes(out, &group_id.to_be_bytes());
    write_bytes(out, &object_id.to_be_bytes());
}

fn write_bytes(out: &mut impl FnMut(u8), bytes: &[u8]) {
    for byte in bytes {
        out(*byte);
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

    fn setup_bytes(channel_id: u16, namespace: &[&[u8]], name: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = std::vec::Vec::new();
        let track = FullTrackName::new(namespace, name);
        MoqSetupChannel::new(channel_id, track).write(&mut |byte| bytes.push(byte));
        bytes
    }

    fn publish_bytes(channel: u16, group: u64, object: u64, payload: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = std::vec::Vec::new();
        MoqPublishObject::new(channel, group, object, payload).write(&mut |byte| bytes.push(byte));
        bytes
    }

    #[test]
    fn test_setup_channel() {
        assert_eq!(
            setup_bytes(0x0102, &[b"mocha_v1", b"acme"], b"msg"),
            b"LINK\0\x64\0\0\0\x18\x01\x02\x02\0\x08mocha_v1\0\x04acme\0\x03msg"
        );
        // no namespace fields
        assert_eq!(
            setup_bytes(7, &[], b"x"),
            b"LINK\0\x64\0\0\0\x06\0\x07\0\0\x01x"
        );
        // the longest message
        let longest = setup_bytes(1, &[&[b'n'; 16][..]; 10], &[b't'; 32]);
        assert_eq!(longest[..10], *b"LINK\0\x64\0\0\0\xD9");
        assert_eq!(longest.len(), 10 + 0xD9);
        assert!(longest.len() <= MAX_MESSAGE_SIZE);
    }

    #[test]
    #[should_panic(expected = "too many track namespace fields")]
    fn test_too_many_namespace_fields() {
        FullTrackName::new(&[&b"a"[..]; 11], b"t");
    }

    #[test]
    #[should_panic(expected = "track namespace field too long")]
    fn test_long_namespace_field() {
        FullTrackName::new(&[b"a", &[1; 17]], b"t");
    }

    #[test]
    #[should_panic(expected = "empty track namespace field")]
    fn test_empty_namespace_field() {
        FullTrackName::new(&[b"a", b""], b"t");
    }

    #[test]
    #[should_panic(expected = "track name too long")]
    fn test_long_track_name() {
        FullTrackName::new(&[b"a"], &[2; 33]);
    }

    #[test]
    #[should_panic(expected = "empty track name")]
    fn test_empty_track_name() {
        FullTrackName::new(&[b"a"], b"");
    }

    #[test]
    fn test_publish_object() {
        assert_eq!(
            publish_bytes(0x0102, GROUP, OBJECT, b"Hi"),
            [b"LINK\0\x65\0\0\0\x14", &ID[..], b"Hi"].concat()
        );
        // no payload
        assert_eq!(publish_bytes(1, 2, 3, b"").len(), 10 + 18);

        // the longest payload
        let longest = publish_bytes(1, 2, 3, &[b'p'; 200]);
        assert_eq!(longest[..10], *b"LINK\0\x65\0\0\0\xDA");
        assert_eq!(longest.len(), 10 + 0xDA);
        assert!(longest.len() <= MAX_MESSAGE_SIZE);
    }

    #[test]
    #[should_panic(expected = "payload too long")]
    fn test_long_payload() {
        MoqPublishObject::new(1, 2, 3, &[0; 201]);
    }

    #[test]
    fn test_get_object() {
        let mut bytes = std::vec::Vec::new();
        MoqGetObject::new(0x0102, GROUP, OBJECT).write(&mut |byte| bytes.push(byte));
        assert_eq!(bytes, [b"LINK\0\x66\0\0\0\x12", &ID[..]].concat());
    }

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
        for size in [0, 2, 200] {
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
        assert!(decode(0x76, &[0; 18 + 201]).is_none());
        for size in 0..ID.len() {
            assert!(decode(0x76, &ID[..size]).is_none());
        }
        // not a tag this handles
        assert!(decode(0x77, ID).is_none());
    }

    #[test]
    fn test_send() {
        // make sure that sending does not panic
        let track = FullTrackName::new(&[b"acme"], b"msg");
        MoqSetupChannel::new(1, track).send();
        MoqPublishObject::new(1, 2, 3, b"Hi").send();
        MoqGetObject::new(1, 2, 3).send();
    }
}
