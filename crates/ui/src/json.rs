//! # JSON Module
//!
//! Encodes and decodes the JSON payloads of MoQ objects.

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
/// The fields can be in any order, and the ones that are not known are skipped.
pub fn decode_roster(payload: &[u8]) -> Option<Roster> {
    let mut user_id = None;
    let mut display_name = None;
    let mut dev_id = None;
    let mut joined_at_ms = None;
    let mut status = None;
    decode_object(payload, |scanner, key| {
        match key {
            b"user_id" => user_id = Some(scanner.id()?),
            b"display_name" => display_name = Some(scanner.string()?),
            b"dev_id" => dev_id = Some(scanner.id()?),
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
        Some(())
    })?;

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

/// The values of the type of a chat message, from section 4.3.4 of the MOCHA chat draft. There can
/// be others, as the draft allows new ones.
pub const CHAT_TYPE_TEXT: u64 = 1;
/// Replaces the text of a message from before.
pub const CHAT_TYPE_EDIT: u64 = 2;

/// The most bytes of the text kept from a chat message. The rest is cut off. This is as much as
/// `Msg::PrintMsg` can have.
pub const MAX_CHAT_TEXT: usize = 160;

/// A chat message from a device, as decoded by `decode_chat`.
pub struct Chat<'a> {
    /// The id as it is in the JSON, which should be hex.
    pub msg_id: &'a [u8],
    pub message_type: u64,
    /// When the message was made, in ms since 1970.
    pub time_ms: u64,
    pub user_id: u32,
    /// The name as it is in the JSON, so escapes are not undone.
    pub display_name: &'a [u8],
    pub dev_id: u32,
    /// The body with the escapes undone, or `None` if there is no body that is a string. Cut off at
    /// `MAX_CHAT_TEXT`.
    pub text: Option<Vec<u8, MAX_CHAT_TEXT>>,
}

/// Decodes a chat message, such as the ones that `encode_chat` makes. The bytes come from another
/// device, so this returns `None` for anything that is not valid, and does not panic.
///
/// The fields can be in any order, and the ones that are not used are skipped. The type of the
/// content is not used either, as the draft says to show a body of an unknown type as plain text.
pub fn decode_chat(payload: &[u8]) -> Option<Chat<'_>> {
    let mut msg_id = None;
    let mut message_type = None;
    let mut time_ms = None;
    let mut user_id = None;
    let mut display_name = None;
    let mut dev_id = None;
    let mut text = None;
    decode_object(payload, |scanner, key| match key {
        b"msgId" => {
            msg_id = Some(scanner.string()?);
            Some(())
        }
        b"type" => {
            message_type = Some(scanner.integer()?);
            Some(())
        }
        b"ts" => {
            time_ms = Some(scanner.integer()?);
            Some(())
        }
        b"sender" => scanner.object(|scanner, key| {
            match key {
                b"userId" => user_id = Some(scanner.id()?),
                b"displayName" => display_name = Some(scanner.string()?),
                b"devId" => dev_id = Some(scanner.id()?),
                _ => scanner.skip_value()?,
            }
            Some(())
        }),
        b"content" => scanner.object(|scanner, key| {
            if key == b"body" && scanner.peek()? == b'"' {
                text = Some(unescape(scanner.string()?)?);
                Some(())
            } else {
                scanner.skip_value()
            }
        }),
        _ => scanner.skip_value(),
    })?;

    Some(Chat {
        msg_id: msg_id?,
        message_type: message_type?,
        time_ms: time_ms?,
        user_id: user_id?,
        display_name: display_name?,
        dev_id: dev_id?,
        text,
    })
}

/// Undoes the escapes in a JSON string, or returns `None` if one is not valid. An escaped UTF-16
/// unit that is not ASCII becomes `?`. What does not fit is cut off.
fn unescape<const N: usize>(string: &[u8]) -> Option<Vec<u8, N>> {
    let mut out = Vec::new(0);
    let mut bytes = string.iter().copied();
    while let Some(byte) = bytes.next() {
        let byte = if byte != b'\\' {
            byte
        } else {
            match bytes.next()? {
                escaped @ (b'"' | b'\\' | b'/') => escaped,
                b'b' => 0x08,
                b'f' => 0x0C,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'u' => {
                    let mut unit = 0;
                    for _ in 0..4 {
                        unit = unit * 16 + char::from(bytes.next()?).to_digit(16)?;
                    }
                    if unit < 0x80 { unit as u8 } else { b'?' }
                }
                _ => return None,
            }
        };
        if out.len() < out.capacity() {
            out.push(byte);
        }
    }
    Some(out)
}

/// Decodes a payload that is one JSON object. See `Scanner::object`.
fn decode_object<'a>(
    payload: &'a [u8],
    field: impl FnMut(&mut Scanner<'a>, &'a [u8]) -> Option<()>,
) -> Option<()> {
    let mut scanner = Scanner {
        data: payload,
        pos: 0,
    };
    scanner.object(field)?;
    // there must be nothing after it
    scanner.peek().is_none().then_some(())
}

/// Reads JSON one byte at a time. Every read is checked against the end. Spaces and new lines
/// between the parts are skipped.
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

    /// The next byte that is not a space, which is not taken.
    fn peek(&mut self) -> Option<u8> {
        loop {
            let byte = *self.data.get(self.pos)?;
            if !matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                return Some(byte);
            }
            self.pos += 1;
        }
    }

    /// Skips spaces and takes the byte after them, which has to be this one.
    fn expect(&mut self, byte: u8) -> Option<()> {
        if self.peek()? != byte {
            return None;
        }
        self.pos += 1;
        Some(())
    }

    /// An object. This calls `field` with each key, which has to take the value.
    fn object(&mut self, mut field: impl FnMut(&mut Self, &'a [u8]) -> Option<()>) -> Option<()> {
        self.expect(b'{')?;
        if self.peek()? == b'}' {
            return self.expect(b'}');
        }
        loop {
            let key = self.string()?;
            self.expect(b':')?;
            field(self, key)?;
            if self.peek()? == b'}' {
                return self.expect(b'}');
            }
            self.expect(b',')?;
        }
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
        self.peek()?;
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

    /// The id of a user or device, which is an integer for now.
    fn id(&mut self) -> Option<u32> {
        u32::try_from(self.integer()?).ok()
    }

    /// Skips a value of any type. This finds the end of it, but does not check that everything in
    /// an object or array is valid. It does not use recursion, as another device could then make
    /// the stack overflow.
    fn skip_value(&mut self) -> Option<()> {
        let mut depth = 0;
        loop {
            match self.peek()? {
                b'"' => {
                    self.string()?;
                }
                b'{' | b'[' => {
                    self.pos += 1;
                    depth += 1;
                }
                b'}' | b']' if depth > 0 => {
                    self.pos += 1;
                    depth -= 1;
                }
                b',' | b':' if depth > 0 => self.pos += 1,
                // a number, true, false or null
                b'-' | b'0'..=b'9' | b'a'..=b'z' => {
                    while let Some(b'-' | b'+' | b'.' | b'0'..=b'9' | b'a'..=b'z' | b'E') =
                        self.data.get(self.pos)
                    {
                        self.pos += 1;
                    }
                }
                _ => return None,
            }
            if depth == 0 {
                return Some(());
            }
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

/// Encodes a text message for a chat track, from section 4.3 of
/// [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/).
///
/// The draft has strings for `userId` and `devId`, but for now they are integers. `time_ms` is in ms
/// since 1970. Each byte of `display_name` and `text` that is not ASCII becomes `?`.
///
/// Returns `None` if the JSON is longer than `MAX_PAYLOAD_SIZE`. Everything except for the text
/// takes about 180 bytes of that.
///
/// TODO `prev` should have the ids of the messages before this one, but not even one of them fits
/// in `MAX_PAYLOAD_SIZE`. It is always empty, which means that they are not known.
pub fn encode_chat(
    msg_id: u128,
    user_id: u32,
    display_name: &[u8],
    dev_id: u32,
    time_ms: u64,
    text: &[u8],
) -> Option<Payload> {
    let mut out = Vec::new(0);
    push_bytes(&mut out, b"{\"msgId\":\"")?;
    for byte in msg_id.to_be_bytes() {
        push_bytes(&mut out, &hex_digits(byte))?;
    }
    push_bytes(&mut out, b"\",\"type\":")?;
    push_integer(&mut out, CHAT_TYPE_TEXT)?;
    push_bytes(&mut out, b",\"ts\":")?;
    push_integer(&mut out, time_ms)?;
    push_bytes(&mut out, b",\"sender\":{\"userId\":")?;
    push_integer(&mut out, u64::from(user_id))?;
    push_bytes(&mut out, b",\"displayName\":")?;
    push_string(&mut out, display_name)?;
    push_bytes(&mut out, b",\"devId\":")?;
    push_integer(&mut out, u64::from(dev_id))?;
    push_bytes(
        &mut out,
        b"},\"content\":{\"type\":\"text/plain\",\"body\":",
    )?;
    push_string(&mut out, text)?;
    push_bytes(&mut out, b"},\"prev\":[]}")?;
    Some(out)
}

/// The value as 2 lower case hex digits.
fn hex_digits(byte: u8) -> [u8; 2] {
    let hex = b"0123456789abcdef";
    [hex[usize::from(byte >> 4)], hex[usize::from(byte & 0xF)]]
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
                let [high, low] = hex_digits(byte);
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
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3,"extra":[1,"status":"active"}"#,
            r#"{"user_id":1,"display_name":"a","dev_id":2,"joined_at":3,"extra":,"status":"active"}"#,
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
    fn test_encode_chat() {
        let text_of = |payload: Payload| {
            std::string::String::from_utf8(payload.data[..payload.len()].to_vec()).unwrap()
        };
        let json = encode_chat(0xA1, 3, b"Device 3", 4, 1_715_788_800_000, br#"Say "Hi""#);
        assert_eq!(
            text_of(json.unwrap()),
            r#"{"msgId":"000000000000000000000000000000a1","type":1,"ts":1715788800000,"sender":{"userId":3,"displayName":"Device 3","devId":4},"content":{"type":"text/plain","body":"Say \"Hi\""},"prev":[]}"#
        );

        // the longest text that fits
        let encode =
            |text: &[u8]| encode_chat(u128::MAX, 3, b"Device 3", 3, 1_715_788_800_000, text);
        assert_eq!(
            text_of(encode(&[b'x'; 19]).unwrap()).len(),
            MAX_PAYLOAD_SIZE
        );
        assert!(encode(&[b'x'; 20]).is_none());
        assert!(encode(&[b'"'; 10]).is_none()); // an escaped quote takes 2 bytes
    }

    fn text_of(chat: &Chat) -> Option<std::vec::Vec<u8>> {
        let text = chat.text.as_ref()?;
        Some(text.data[..text.len()].to_vec())
    }

    #[test]
    fn test_decode_chat() {
        let text = b"a\"\\\n\x01/";
        let payload = encode_chat(0xA1, 3, b"B", 4, 5, text).unwrap();
        let chat = decode_chat(&payload.data[..payload.len()]).unwrap();
        assert_eq!(chat.msg_id, b"000000000000000000000000000000a1");
        assert_eq!(chat.message_type, CHAT_TYPE_TEXT);
        assert_eq!(chat.time_ms, 5);
        assert_eq!(chat.user_id, 3);
        assert_eq!(chat.display_name, b"B");
        assert_eq!(chat.dev_id, 4);
        assert_eq!(text_of(&chat).unwrap(), text);

        // in another order, with spaces, and with every field of the draft and some unknown ones
        let chat = decode_chat(
            br#" { "prev" : [ "aa" , "bb" ], "ext": {"a": [{}, [], {"b": "}"}], "c": null},
                "content": {"body": "Hi", "type": "text/markdown", "x": {"body": "no"}},
                "expires": 0, "threadId": "cc", "replaces": "dd", "ok": true, "n": -1.5E+3,
                "sender": {"devId": 1, "x": false, "displayName": "", "userId": 2},
                "ts": 7, "type": 2, "msgId": "ee" } "#,
        )
        .unwrap();
        assert_eq!(chat.msg_id, b"ee");
        assert_eq!(chat.message_type, CHAT_TYPE_EDIT);
        assert_eq!(chat.time_ms, 7);
        assert_eq!(chat.user_id, 2);
        assert_eq!(chat.dev_id, 1);
        assert_eq!(text_of(&chat).unwrap(), b"Hi");
    }

    /// Decodes a message with this after the sender
    fn text_after_sender(rest: &str) -> Option<Option<std::vec::Vec<u8>>> {
        let json = std::format!(
            r#"{{"msgId":"a","type":1,"ts":1,"sender":{{"userId":1,"displayName":"b","devId":1}}{rest}}}"#
        );
        decode_chat(json.as_bytes()).map(|chat| text_of(&chat))
    }

    #[test]
    fn test_decode_chat_text() {
        // there does not have to be a body, such as in a delete message
        for rest in ["", r#","content":{}"#, r#","content":{"body":[1,{"a":2}]}"#] {
            assert_eq!(text_after_sender(rest), Some(None), "{rest}");
        }
        for (body, expected) in [
            ("", Some("")),
            (r#"\b\f\n\r\t\/\"\\"#, Some("\x08\x0C\n\r\t/\"\\")),
            (r#"\u0041\u00e9\uD83D\ude00"#, Some("A???")),
            ("Zoé", Some("Zoé")),
            (r#"\x"#, None),
            (r#"\u12"#, None),
            (r#"\u12g4"#, None),
        ] {
            let text = text_after_sender(&std::format!(r#","content":{{"body":"{body}"}}"#));
            let expected = expected.map(|text| Some(text.as_bytes().to_vec()));
            assert_eq!(text, expected, "{body}");
        }

        // a text that is too long is cut off
        let long = "x".repeat(MAX_CHAT_TEXT + 1);
        let text = text_after_sender(&std::format!(r#","content":{{"body":"{long}"}}"#));
        assert_eq!(text.unwrap().unwrap(), [b'x'; MAX_CHAT_TEXT]);
    }

    #[test]
    fn test_decode_chat_invalid() {
        for json in [
            "Hello", // plain text from older firmware
            "{}",
            r#"{"msgId":"a","type":1,"ts":1}"#,
            r#"{"msgId":"a","type":1,"ts":1,"sender":{"userId":1,"displayName":"b"}}"#,
            r#"{"msgId":"a","type":1,"ts":1,"sender":{"userId":"1","displayName":"b","devId":1}}"#,
            r#"{"msgId":1,"type":1,"ts":1,"sender":{"userId":1,"displayName":"b","devId":1}}"#,
        ] {
            assert!(decode_chat(json.as_bytes()).is_none(), "{json}");
        }

        // no prefix of a valid message is valid, and none of them panic
        let payload = encode_chat(1, 1, b"b", 1, 1, b"\"\n").unwrap();
        for end in 0..payload.len() {
            assert!(decode_chat(&payload.data[..end]).is_none(), "{end}");
        }
        // nesting does not use the stack
        assert!(decode_chat(&[b"{\"a\":".as_slice(), &[b'['; 100_000]].concat()).is_none());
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
