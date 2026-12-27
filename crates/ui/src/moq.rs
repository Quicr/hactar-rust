//! # MoQ Module
//!
//! Messages that ask the NET CPU to do things with MoQ, using the terminology of
//! [MOQT](https://datatracker.ietf.org/doc/draft-ietf-moq-transport/) and
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/).
//!
//! `MoqSetupChannel` gives a full track name a channel id. After that, the channel id
//! is used as shorthand for the full track name, for example in `MoqPublishObject`.
//!
//! ## Format
//!
//! Each message is a TLV on the serial link to the NET CPU: the sync word, a 16 bit tag, a
//! 32 bit length and then the value. All integers are big endian.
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
//! Value of `MoqPublishObject`:
//!
//! | Field      | Size                  |
//! |------------|-----------------------|
//! | channel id | 2                     |
//! | group id   | 8                     |
//! | object id  | 8                     |
//! | payload    | the rest of the value |

// TODO remove when a task sends these messages
#![allow(dead_code)]

use crate::tasks::netlink_task::SYNC_WORD;
use hal::uart;

/// Tags of the TLVs sent to NET. 0x62 and 0x63 are used by other firmware for this link.
const TAG_MOQ_SETUP_CHANNEL: u16 = 0x64;
const TAG_MOQ_PUBLISH_OBJECT: u16 = 0x65;

/// The most bytes NET accepts in the value of a TLV.
const MAX_VALUE_SIZE: usize = 640;

/// The most fields in a track namespace. MOQT allows 32.
pub const MAX_NAMESPACE_FIELDS: usize = 10;

/// The most bytes in each field of a track namespace.
pub const MAX_NAMESPACE_FIELD_SIZE: usize = 16;

/// The most bytes in a track name.
pub const MAX_TRACK_NAME_SIZE: usize = 32;

/// Size of the channel id, group id and object id before the payload of an object
const PUBLISH_HEADER_SIZE: usize = 2 + 8 + 8;

/// The most bytes in the payload of an object.
pub const MAX_PAYLOAD_SIZE: usize = MAX_VALUE_SIZE - PUBLISH_HEADER_SIZE;

// The longest full track name has to fit in a TLV
const _: () = assert!(
    2 + 1 + MAX_NAMESPACE_FIELDS * (2 + MAX_NAMESPACE_FIELD_SIZE) + 2 + MAX_TRACK_NAME_SIZE
        <= MAX_VALUE_SIZE
);

/// Why a MoQ message could not be made.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum MoqError {
    /// More than `MAX_NAMESPACE_FIELDS` fields in the track namespace.
    TooManyNamespaceFields,
    /// A track namespace field is empty or longer than `MAX_NAMESPACE_FIELD_SIZE`.
    BadNamespaceFieldSize,
    /// The track name is empty or longer than `MAX_TRACK_NAME_SIZE`.
    BadTrackNameSize,
    /// The payload is longer than `MAX_PAYLOAD_SIZE`.
    PayloadTooLong,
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
    pub fn new(namespace: &'a [&'a [u8]], name: &'a [u8]) -> Result<Self, MoqError> {
        if namespace.len() > MAX_NAMESPACE_FIELDS {
            return Err(MoqError::TooManyNamespaceFields);
        }
        for field in namespace {
            if field.is_empty() || field.len() > MAX_NAMESPACE_FIELD_SIZE {
                return Err(MoqError::BadNamespaceFieldSize);
            }
        }
        if name.is_empty() || name.len() > MAX_TRACK_NAME_SIZE {
            return Err(MoqError::BadTrackNameSize);
        }
        Ok(FullTrackName { namespace, name })
    }
}

/// Tells NET which full track name a channel id stands for. Send this before any
/// other message that uses the channel id.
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
    pub fn new(
        channel_id: u16,
        group_id: u64,
        object_id: u64,
        payload: &'a [u8],
    ) -> Result<Self, MoqError> {
        if payload.len() > MAX_PAYLOAD_SIZE {
            return Err(MoqError::PayloadTooLong);
        }
        Ok(MoqPublishObject {
            channel_id,
            group_id,
            object_id,
            payload,
        })
    }

    /// Sends this message to the NET CPU. Do not call this from an interrupt handler.
    ///
    /// This waits while the USART2 transmit ring buffer is full, which takes about 9 ms
    /// for the longest payload.
    pub fn send(&self) {
        self.write(&mut uart::write2);
    }

    fn write(&self, out: &mut impl FnMut(u8)) {
        write_header(
            out,
            TAG_MOQ_PUBLISH_OBJECT,
            PUBLISH_HEADER_SIZE + self.payload.len(),
        );
        write_bytes(out, &self.channel_id.to_be_bytes());
        write_bytes(out, &self.group_id.to_be_bytes());
        write_bytes(out, &self.object_id.to_be_bytes());
        write_bytes(out, self.payload);
    }
}

/// Writes the start of a TLV: sync word, tag and length of the value.
fn write_header(out: &mut impl FnMut(u8), tag: u16, value_size: usize) {
    write_bytes(out, &SYNC_WORD);
    write_bytes(out, &tag.to_be_bytes());
    write_bytes(out, &(value_size as u32).to_be_bytes());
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

    fn setup_bytes(channel_id: u16, namespace: &[&[u8]], name: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = std::vec::Vec::new();
        let track = FullTrackName::new(namespace, name).unwrap();
        MoqSetupChannel::new(channel_id, track).write(&mut |byte| bytes.push(byte));
        bytes
    }

    fn publish_bytes(channel: u16, group: u64, object: u64, payload: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = std::vec::Vec::new();
        MoqPublishObject::new(channel, group, object, payload)
            .unwrap()
            .write(&mut |byte| bytes.push(byte));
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
    }

    #[test]
    fn test_full_track_name_limits() {
        let ok = |namespace: &[&[u8]], name: &[u8]| FullTrackName::new(namespace, name).map(|_| ());

        assert_eq!(ok(&[&[1; 16][..]; 10], &[2; 32]), Ok(()));
        assert_eq!(
            ok(&[&b"a"[..]; 11], b"t"),
            Err(MoqError::TooManyNamespaceFields)
        );
        assert_eq!(
            ok(&[b"a", &[1; 17]], b"t"),
            Err(MoqError::BadNamespaceFieldSize)
        );
        assert_eq!(ok(&[b"a", b""], b"t"), Err(MoqError::BadNamespaceFieldSize));
        assert_eq!(ok(&[b"a"], &[2; 33]), Err(MoqError::BadTrackNameSize));
        assert_eq!(ok(&[b"a"], b""), Err(MoqError::BadTrackNameSize));
    }

    #[test]
    fn test_publish_object() {
        assert_eq!(
            publish_bytes(0x0102, 0x1112131415161718, 0x2122232425262728, b"Hi"),
            b"LINK\0\x65\0\0\0\x14\x01\x02\
              \x11\x12\x13\x14\x15\x16\x17\x18\x21\x22\x23\x24\x25\x26\x27\x28Hi"
        );
        // no payload
        assert_eq!(publish_bytes(1, 2, 3, b"").len(), 10 + 18);

        // the longest payload
        let longest = publish_bytes(1, 2, 3, &[b'p'; MAX_PAYLOAD_SIZE]);
        assert_eq!(longest[..10], *b"LINK\0\x65\0\0\x02\x80");
        assert_eq!(longest.len(), 10 + 640);
        assert_eq!(
            MoqPublishObject::new(1, 2, 3, &[0; MAX_PAYLOAD_SIZE + 1]),
            Err(MoqError::PayloadTooLong)
        );
    }

    #[test]
    fn test_send() {
        // make sure that sending does not panic
        let track = FullTrackName::new(&[b"acme"], b"msg").unwrap();
        MoqSetupChannel::new(1, track).send();
        MoqPublishObject::new(1, 2, 3, b"Hi").unwrap().send();
    }
}
