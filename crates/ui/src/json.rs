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
    /// The device has left the channel. Nothing sends this yet.
    Departed,
}

/// The most bytes of the display name kept from a roster. The rest is cut off.
pub const MAX_ROSTER_NAME: usize = 32;

/// A roster object from a device, as decoded by `decode_roster`.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Roster {
    pub user_id: u32,
    /// The name as it is in the JSON, so escapes are not undone. Cut off at `MAX_ROSTER_NAME`.
    pub display_name: Vec<u8, MAX_ROSTER_NAME>,
    pub dev_id: u32,
    pub joined_at_ms: u64,
    pub status: RosterStatus,
}

/// Decodes a roster object, such as the ones that `encode_roster` makes. The bytes come from
/// another device, so this returns `None` for anything that is not valid, and does not panic.
///
/// The fields can be in any order, and the ones that are not known are skipped. There are no
/// spaces, as `encode_roster` does not write any.
pub fn decode_roster(payload: &[u8]) -> Option<Roster> {
    let mut scanner = Scanner {
        data: payload,
        pos: 0,
    };
    scanner.expect(b'{')?;
    let mut user_id = None;
    let mut display_name = None;
    let mut dev_id = None;
    let mut joined_at_ms = None;
    let mut status = None;
    loop {
        let key = scanner.string()?;
        scanner.expect(b':')?;
        match key {
            b"user_id" => user_id = Some(u32::try_from(scanner.integer()?).ok()?),
            b"display_name" => display_name = Some(scanner.string()?),
            b"dev_id" => dev_id = Some(u32::try_from(scanner.integer()?).ok()?),
            b"joined_at" => joined_at_ms = Some(scanner.integer()?),
            b"status" => {
                status = Some(match scanner.string()? {
                    b"active" => RosterStatus::Active,
                    b"departed" => RosterStatus::Departed,
                    _ => return None,
                })
            }
            _ => scanner.skip_value()?,
        }
        match scanner.take_byte()? {
            b',' => {}
            b'}' => break,
            _ => return None,
        }
    }
    if scanner.pos != payload.len() {
        return None;
    }

    let name: &[u8] = display_name?;
    let mut kept: Vec<u8, MAX_ROSTER_NAME> = Vec::new(0);
    for &byte in name.iter().take(kept.capacity()) {
        kept.push(byte);
    }
    Some(Roster {
        user_id: user_id?,
        display_name: kept,
        dev_id: dev_id?,
        joined_at_ms: joined_at_ms?,
        status: status?,
    })
}

/// Reads the JSON of a roster one byte at a time. Every read is checked against the end.
struct Scanner<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn take_byte(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        (self.take_byte()? == byte).then_some(())
    }

    /// A string without its quotes. The bytes are not changed, so escapes are left in.
    fn string(&mut self) -> Option<&'a [u8]> {
        self.expect(b'"')?;
        let data = self.data;
        let start = self.pos;
        loop {
            match self.take_byte()? {
                b'"' => return Some(&data[start..self.pos - 1]),
                b'\\' => {
                    self.take_byte()?;
                }
                _ => {}
            }
        }
    }

    /// An integer in decimal, which must fit in a `u64`.
    fn integer(&mut self) -> Option<u64> {
        let start = self.pos;
        let mut value: u64 = 0;
        while let Some(digit @ b'0'..=b'9') = self.data.get(self.pos).copied() {
            value = value
                .checked_mul(10)?
                .checked_add(u64::from(digit - b'0'))?;
            self.pos += 1;
        }
        (self.pos > start).then_some(value)
    }

    /// A value that is a string or an integer, which is then skipped.
    fn skip_value(&mut self) -> Option<()> {
        match *self.data.get(self.pos)? {
            b'"' => self.string().map(|_| ()),
            b'0'..=b'9' => self.integer().map(|_| ()),
            _ => None,
        }
    }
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

    fn roster_of(json: &str) -> Option<Roster> {
        decode_roster(json.as_bytes())
    }

    fn name_of(roster: &Roster) -> &[u8] {
        &roster.display_name.data[..roster.display_name.len()]
    }

    #[test]
    fn test_decode_roster() {
        let payload = encode_roster(
            3,
            b"Alice Smith",
            4,
            1_715_788_000_000,
            RosterStatus::Active,
        )
        .unwrap();
        let roster = decode_roster(&payload.data[..payload.len()]).unwrap();
        assert_eq!(roster.user_id, 3);
        assert_eq!(name_of(&roster), b"Alice Smith");
        assert_eq!(roster.dev_id, 4);
        assert_eq!(roster.joined_at_ms, 1_715_788_000_000);
        assert_eq!(roster.status, RosterStatus::Active);

        // in any order, with a field that is not known, and departed
        let roster = roster_of(
            r#"{"extra":"x","status":"departed","joined_at":5,"dev_id":6,"display_name":"B","user_id":7,"n":12}"#,
        )
        .unwrap();
        assert_eq!(roster.status, RosterStatus::Departed);
        assert_eq!(roster.user_id, 7);
        assert_eq!(roster.dev_id, 6);
        assert_eq!(roster.joined_at_ms, 5);
        assert_eq!(name_of(&roster), b"B");
    }

    #[test]
    fn test_decode_roster_escapes_and_length() {
        // the escapes are kept, as they are in the JSON
        let roster = roster_of(
            r#"{"user_id":1,"display_name":"a\"b\\c","dev_id":2,"joined_at":3,"status":"active"}"#,
        )
        .unwrap();
        assert_eq!(name_of(&roster), br#"a\"b\\c"#);

        // a name that is too long is cut off
        let long = "x".repeat(40);
        let json = std::format!(
            r#"{{"user_id":1,"display_name":"{long}","dev_id":2,"joined_at":3,"status":"active"}}"#
        );
        let roster = roster_of(&json).unwrap();
        assert_eq!(name_of(&roster), "x".repeat(MAX_ROSTER_NAME).as_bytes());
    }

    #[test]
    fn test_decode_roster_invalid() {
        for json in [
            "",
            "[]",
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3}"#, // no status
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3,"status":"away"}"#,
            r#"{"user_id":-1,"display_name":"a","dev_id":2,"joined_at":3,"status":"active"}"#,
            r#"{"user_id":4294967296,"display_name":"a","dev_id":2,"joined_at":3,"status":"active"}"#,
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":18446744073709551616,"status":"active"}"#,
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3,"status":"active"}x"#,
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3,"status":"active",}"#,
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3,"extra":[1],"status":"active"}"#,
            r#"{"user_id":1,"display_name":"a" "dev_id":2}"#,
        ] {
            assert!(roster_of(json).is_none(), "{json}");
        }

        // no prefix of a valid roster is a valid roster, and none of them panic
        let json =
            r#"{"user_id":1,"display_name":"a\"","dev_id":2,"joined_at":3,"status":"active"}"#;
        for end in 0..json.len() {
            assert!(roster_of(&json[..end]).is_none(), "{end}");
        }
        assert!(roster_of(json).is_some());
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
