//! # JSON Module
//!
//! Encodes the JSON payloads of MoQ objects.

use crate::moq::MAX_PAYLOAD_SIZE;
use nstd::vec::Vec;

type Payload = Vec<u8, MAX_PAYLOAD_SIZE>;

/// The most digits in a `u64`
const MAX_DIGITS: usize = 20;

/// Whether a device is in a chat channel.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RosterStatus {
    Active,
    /// Only the tests use this until the firmware can leave a channel.
    #[cfg_attr(not(test), expect(dead_code))]
    Departed,
}

/// Encodes the object for a roster track, from section 8.3 of
/// [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/).
///
/// The draft has strings for `user_id` and `dev_id`, but for now they are integers.
/// `joined_at_ms` is in ms since 1970. Each byte of `display_name` that is not ASCII becomes `?`.
///
/// Returns `None` if the JSON is longer than `MAX_PAYLOAD_SIZE`.
pub fn encode_roster(
    user_id: u32,
    display_name: &[u8],
    dev_id: u32,
    joined_at_ms: u64,
    status: RosterStatus,
) -> Option<Payload> {
    let status = match status {
        RosterStatus::Active => "active",
        RosterStatus::Departed => "departed",
    };

    let mut out = Vec::new(0);
    push_bytes(&mut out, b"{\"user_id\":")?;
    push_integer(&mut out, u64::from(user_id))?;
    push_bytes(&mut out, b",\"display_name\":")?;
    push_string(&mut out, display_name)?;
    push_bytes(&mut out, b",\"dev_id\":")?;
    push_integer(&mut out, u64::from(dev_id))?;
    push_bytes(&mut out, b",\"joined_at\":")?;
    push_integer(&mut out, joined_at_ms)?;
    push_bytes(&mut out, b",\"status\":")?;
    push_string(&mut out, status.as_bytes())?;
    push_bytes(&mut out, b"}")?;
    Some(out)
}

/// Adds the bytes, or returns `None` if they do not all fit.
fn push_bytes<const N: usize>(out: &mut Vec<u8, N>, bytes: &[u8]) -> Option<()> {
    if bytes.len() > out.capacity() - out.len() {
        return None;
    }
    for byte in bytes {
        out.push(*byte);
    }
    Some(())
}

/// Adds the value in decimal, or returns `None` if it does not fit.
pub fn push_integer<const N: usize>(out: &mut Vec<u8, N>, mut value: u64) -> Option<()> {
    let mut digits = [0; MAX_DIGITS];
    let mut start = MAX_DIGITS;
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    push_bytes(out, &digits[start..])
}

/// Adds the text in quotes, and escapes the characters that JSON does not allow in a string.
/// Each byte that is not ASCII becomes `?`, so the JSON is always valid UTF-8.
fn push_string(out: &mut Payload, text: &[u8]) -> Option<()> {
    push_bytes(out, b"\"")?;
    for &byte in text {
        match byte {
            b'"' | b'\\' => push_bytes(out, &[b'\\', byte])?,
            0..=0x1F => {
                let hex = b"0123456789abcdef";
                let high = hex[usize::from(byte >> 4)];
                let low = hex[usize::from(byte & 0xF)];
                push_bytes(out, &[b'\\', b'u', b'0', b'0', high, low])?;
            }
            0x80.. => push_bytes(out, b"?")?,
            _ => push_bytes(out, &[byte])?,
        }
    }
    push_bytes(out, b"\"")
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    /// The JSON as text, for a device where only the name and status matter
    fn encode(display_name: impl AsRef<[u8]>, status: RosterStatus) -> Option<std::string::String> {
        let payload = encode_roster(3, display_name.as_ref(), 4, 1_715_788_000_000, status)?;
        let bytes = payload.data[..payload.len()].to_vec();
        Some(std::string::String::from_utf8(bytes).expect("valid UTF-8"))
    }

    #[test]
    fn test_roster() {
        assert_eq!(
            encode("Alice Smith", RosterStatus::Active).unwrap(),
            r#"{"user_id":3,"display_name":"Alice Smith","dev_id":4,"joined_at":1715788000000,"status":"active"}"#
        );
        assert_eq!(
            encode("", RosterStatus::Departed).unwrap(),
            r#"{"user_id":3,"display_name":"","dev_id":4,"joined_at":1715788000000,"status":"departed"}"#
        );
    }

    #[test]
    fn test_integers() {
        for (value, expected) in [(0, "0"), (10, "10"), (u64::MAX, "18446744073709551615")] {
            let mut out = Payload::new(0);
            push_integer(&mut out, value).unwrap();
            assert_eq!(out.data[..out.len()], *expected.as_bytes());
        }
    }

    #[test]
    fn test_escaped_name() {
        let json = encode("a\"b\\c\n\u{1f}", RosterStatus::Active).unwrap();
        assert!(json.contains(r#""display_name":"a\"b\\c\u000a\u001f","#));
    }

    #[test]
    fn test_name_that_is_not_ascii() {
        // each byte is replaced, and this character has 2 in UTF-8
        let json = encode("Zoé~\u{7f}", RosterStatus::Active).unwrap();
        assert!(json.contains("\"display_name\":\"Zo??~\u{7f}\","));

        // not valid UTF-8
        let json = encode(b"a\x80b\xFF", RosterStatus::Active).unwrap();
        assert!(json.contains(r#""display_name":"a?b?","#));
    }

    #[test]
    fn test_too_long() {
        let empty = encode("", RosterStatus::Active).unwrap().len();
        let longest = "x".repeat(MAX_PAYLOAD_SIZE - empty);
        let json = encode(&longest, RosterStatus::Active).unwrap();
        assert_eq!(json.len(), MAX_PAYLOAD_SIZE);

        let too_long = "x".repeat(longest.len() + 1);
        assert_eq!(encode(&too_long, RosterStatus::Active), None);
    }
}
