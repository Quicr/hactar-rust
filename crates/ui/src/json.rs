//! # JSON Module
//!
//! Encodes and decodes the JSON payloads of MoQ objects, and compresses and decompresses them.

use crate::moq::MAX_PAYLOAD_SIZE;
use crate::stack;
use core::hint::black_box;
use hal::timer;
use nstd::vec::Vec;
use nstd::{error, info};

type Payload = Vec<u8, MAX_PAYLOAD_SIZE>;

/// The most bytes of JSON, before it is compressed or after it is decompressed. This is enough for a
/// chat message with `MAX_CHAT_TEXT` bytes of text and the longest ids, if only a few of the bytes
/// have to be escaped.
pub const MAX_JSON_SIZE: usize = 384;

type Json = Vec<u8, MAX_JSON_SIZE>;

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
/// Returns `None` if the JSON is longer than `MAX_JSON_SIZE`.
pub fn encode_roster(
    user_id: u32,
    display_name: &[u8],
    dev_id: u32,
    joined_at_ms: u64,
    status: RosterStatus,
) -> Option<Json> {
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
/// Returns `None` if the JSON is longer than `MAX_JSON_SIZE`. Everything except for the text
/// takes about 180 bytes of that.
///
/// TODO `prev` should have the ids of the messages before this one, but there is no space for them
/// after a long text. It is always empty, which means that they are not known.
pub fn encode_chat(
    msg_id: u128,
    user_id: u32,
    display_name: &[u8],
    dev_id: u32,
    time_ms: u64,
    text: &[u8],
) -> Option<Json> {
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
fn push_string(out: &mut Json, text: &[u8]) -> Option<()> {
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

/// The text that `compress_A` and `decompress_A` have in common, which a compressed message can copy
/// from. It is what `encode_roster` and `encode_chat` make, without the values that change. What is
/// used the most is at the end, as that takes fewer bits to copy.
///
/// Both sides must have exactly the same dictionary. With another one, what was compressed is not
/// decoded, or is decoded to the wrong text without an error.
const DICTIONARY_A: &[u8] = concat!(
    r#"departed"}"#,
    r#"{"user_id":,"display_name":"Device ","dev_id":,"joined_at":17,"status":"active"}"#,
    r#"{"msgId":"","type":1,"ts":17,"sender":{"userId":,"displayName":"Device ","devId":},"#,
    r#""content":{"type":"text/plain","body":""},"prev":[]}"#,
)
.as_bytes();

/// The values of the type of a deflate block. Type 2, with dynamic Huffman codes, is not supported.
const BLOCK_STORED: u32 = 0;
const BLOCK_FIXED: u32 = 1;

/// The symbol for the end of a block. The ones below it are bytes, and the ones above it lengths.
const END_OF_BLOCK: u32 = 256;
const FIRST_LENGTH_SYMBOL: u32 = 257;

/// The number of symbols for lengths and distances. There are codes for 2 more of each, which are
/// not valid.
const NUM_LENGTH_SYMBOLS: u32 = 29;
const NUM_DISTANCE_SYMBOLS: u32 = 30;
const DISTANCE_SYMBOL_BITS: u32 = 5;

/// The limits of deflate for a match, which is a copy of bytes from before.
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const MAX_DISTANCE: usize = 32_768;

/// Compresses the JSON of a roster or chat message as raw deflate, from
/// [RFC 1951](https://datatracker.ietf.org/doc/html/rfc1951), with `DICTIONARY_A` as the preset
/// dictionary. It is one block with the fixed Huffman codes.
///
/// Any bytes can be compressed, but what is not like the dictionary can become longer. There is no
/// header or checksum. Returns `None` if the result is longer than `MAX_PAYLOAD_SIZE`.
///
/// This compares each position with everything before it, so it needs no table in RAM, but the time
/// it takes grows with the square of the length.
///
/// This is not inlined, so that `perf_test` can measure its stack.
///
/// This is version A of the compression, with version A of the dictionary. A change to either one
/// needs a new version. `encode_compressed_chat` and `encode_compressed_roster` mark the result
/// with `VERSION_A`.
#[inline(never)]
#[allow(non_snake_case)]
pub fn compress_A(json: &[u8]) -> Option<Payload> {
    let mut writer = BitWriter {
        out: Vec::new(0),
        bits: 0,
        num_bits: 0,
    };
    writer.bits(1, 1)?; // this is the last block
    writer.bits(BLOCK_FIXED, 2)?;

    let mut pos = 0;
    while pos < json.len() {
        if let Some((length, distance)) = longest_match(json, pos) {
            let (symbol, extra_bits, extra) = symbol_for(length, NUM_LENGTH_SYMBOLS, length_symbol);
            writer.symbol(FIRST_LENGTH_SYMBOL + symbol)?;
            writer.bits(extra, extra_bits)?;
            let (symbol, extra_bits, extra) =
                symbol_for(distance, NUM_DISTANCE_SYMBOLS, distance_symbol);
            writer.code(symbol, DISTANCE_SYMBOL_BITS)?;
            writer.bits(extra, extra_bits)?;
            pos += length;
        } else {
            writer.symbol(u32::from(json[pos]))?;
            pos += 1;
        }
    }
    writer.symbol(END_OF_BLOCK)?;
    writer.finish()
}

/// Undoes `compress_A`. The bytes come from another device, so this returns `None` for anything that
/// is not valid, and does not panic. It also returns `None` if the result is longer than `N`.
///
/// This can decode raw deflate from other software that uses the same dictionary, but only stored
/// blocks and ones with the fixed Huffman codes. For zlib, that needs the strategy `Z_FIXED`.
///
/// There is no checksum, so bytes that were changed on the way can also decode to the wrong text.
///
/// This is not inlined, so that `perf_test` can measure its stack.
#[inline(never)]
#[allow(non_snake_case)]
pub fn decompress_A<const N: usize>(data: &[u8]) -> Option<Vec<u8, N>> {
    let mut reader = BitReader { data, pos: 0 };
    let mut out = Vec::new(0);
    loop {
        let is_last = reader.bits(1)? == 1;
        match reader.bits(2)? {
            BLOCK_STORED => push_bytes(&mut out, reader.stored()?)?,
            BLOCK_FIXED => decompress_fixed(&mut reader, &mut out)?,
            _ => return None,
        }
        if is_last {
            break;
        }
    }
    // there must be nothing after it
    (reader.pos.div_ceil(8) == data.len()).then_some(out)
}

/// Compresses and decompresses a chat message with the text "hello", and logs the time and stack
/// that each of them takes.
///
/// On Jan 1, 2026 on EV19
///    Compress chat: 186 to 70 bytes, 1184 us, 536 bytes of stack
///    Decompress chat: 70 to 186 bytes, 83 us, 304 bytes of stack
///
/// The stack does not include the result, which is in the stack of the caller and takes a bit more
/// than `MAX_PAYLOAD_SIZE` or `MAX_JSON_SIZE`. It is 0 in the simulator. An interrupt can add to the time and stack.
///
/// This repaints the stack, so what was used before can not be measured any more after it.
#[inline(never)]
pub fn perf_test() {
    let msg_id = 0x0f8b_3c1d_92e7_4a56_b0d4_7e19_c8a2_f635;
    let Some(json) = encode_chat(msg_id, 3, b"Device 3", 3, 1_798_761_600_123, b"hello") else {
        error!("Compression test message is too long");
        return;
    };
    let json = &json.data[..json.len()];

    // `black_box` keeps the compiler from moving the work out of the part that is measured
    let top = stack::repaint();
    let start_time = timer::current_time();
    let compressed = black_box(compress_A(black_box(json)));
    let duration = timer::current_time().sub(start_time);
    let stack_usage = stack::used_below(top);

    let Some(compressed) = compressed else {
        error!("Compression test failed to compress");
        return;
    };
    let compressed = &compressed.data[..compressed.len()];
    info!(
        "Compress chat: {} to {} bytes, {} us, {} bytes of stack",
        json.len(),
        compressed.len(),
        duration.as_u64(),
        stack_usage
    );

    let top = stack::repaint();
    let start_time = timer::current_time();
    let out: Option<Json> = black_box(decompress_A(black_box(compressed)));
    let duration = timer::current_time().sub(start_time);
    let stack_usage = stack::used_below(top);

    let Some(out) = out.filter(|out| out.data[..out.len()] == *json) else {
        error!("Compression test failed to decompress");
        return;
    };
    info!(
        "Decompress chat: {} to {} bytes, {} us, {} bytes of stack",
        compressed.len(),
        out.len(),
        duration.as_u64(),
        stack_usage
    );
}

/// The first byte of a payload that is compressed with `compress_A`, which is the rest of it. JSON
/// that is not compressed starts with `{`, so no version can be that.
pub const VERSION_A: u8 = b'A';

/// How a payload that is sent is encoded.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Scheme {
    /// `VERSION_A`, then the JSON compressed with `compress_A`.
    A,
    /// The JSON as it is.
    // only the tests send this now
    #[allow(dead_code)]
    J,
}

/// Returns `json` encoded with this scheme, or `None` if that is longer than `MAX_PAYLOAD_SIZE`.
fn encode_payload(scheme: Scheme, json: &Json) -> Option<Payload> {
    let json = &json.data[..json.len()];
    let mut out = Vec::new(0);
    match scheme {
        Scheme::J => push_bytes(&mut out, json)?,
        Scheme::A => {
            let compressed = compress_A(json)?;
            push_bytes(&mut out, &[VERSION_A])?;
            push_bytes(&mut out, &compressed.data[..compressed.len()])?;
        }
    }
    Some(out)
}

/// `encode_roster`, and then encodes the JSON with this scheme.
pub fn encode_compressed_roster(
    scheme: Scheme,
    user_id: u32,
    display_name: &[u8],
    dev_id: u32,
    joined_at_ms: u64,
    status: RosterStatus,
) -> Option<Payload> {
    let json = encode_roster(user_id, display_name, dev_id, joined_at_ms, status)?;
    encode_payload(scheme, &json)
}

/// `encode_chat`, and then encodes the JSON with this scheme. The JSON has to fit in
/// `MAX_JSON_SIZE`, and the result in `MAX_PAYLOAD_SIZE`.
pub fn encode_compressed_chat(
    scheme: Scheme,
    msg_id: u128,
    user_id: u32,
    display_name: &[u8],
    dev_id: u32,
    time_ms: u64,
    text: &[u8],
) -> Option<Payload> {
    let json = encode_chat(msg_id, user_id, display_name, dev_id, time_ms, text)?;
    encode_payload(scheme, &json)
}

/// `decode_roster` for a payload that starts with `VERSION_A` or with the `{` of JSON. Returns
/// `None` for any other first byte.
pub fn decode_compressed_roster(payload: &[u8]) -> Option<Roster> {
    match payload {
        [b'{', ..] => decode_roster(payload),
        [VERSION_A, compressed @ ..] => {
            let json: Json = decompress_A(compressed)?;
            decode_roster(&json.data[..json.len()])
        }
        _ => None,
    }
}

/// `decode_chat` for a payload that starts with `VERSION_A` or with the `{` of JSON. Returns `None`
/// for any other first byte. Compressed JSON is decompressed to `buffer`, which the result then
/// points into.
pub fn decode_compressed_chat<'a>(payload: &'a [u8], buffer: &'a mut Json) -> Option<Chat<'a>> {
    match payload {
        [b'{', ..] => decode_chat(payload),
        [VERSION_A, compressed @ ..] => {
            *buffer = decompress_A(compressed)?;
            decode_chat(&buffer.data[..buffer.len()])
        }
        _ => None,
    }
}

/// Decodes the rest of a block that has the fixed Huffman codes.
fn decompress_fixed<const N: usize>(reader: &mut BitReader, out: &mut Vec<u8, N>) -> Option<()> {
    loop {
        let symbol = reader.symbol()?;
        if symbol == END_OF_BLOCK {
            return Some(());
        }
        if symbol < END_OF_BLOCK {
            push_bytes(out, &[symbol as u8])?;
            continue;
        }

        let symbol = symbol - FIRST_LENGTH_SYMBOL;
        if symbol >= NUM_LENGTH_SYMBOLS {
            return None;
        }
        let (base, extra_bits) = length_symbol(symbol);
        let length = base + reader.bits(extra_bits)? as usize;

        let symbol = reader.code(DISTANCE_SYMBOL_BITS)?;
        if symbol >= NUM_DISTANCE_SYMBOLS {
            return None;
        }
        let (base, extra_bits) = distance_symbol(symbol);
        let distance = base + reader.bits(extra_bits)? as usize;

        // one byte at a time, as a match can copy bytes that it added itself
        let start = (DICTIONARY_A.len() + out.len()).checked_sub(distance)?;
        for pos in start..start + length {
            let byte = byte_after_dictionary(&out.data, pos);
            push_bytes(out, &[byte])?;
        }
    }
}

/// The byte at this position in the dictionary with `data` after it.
fn byte_after_dictionary(data: &[u8], pos: usize) -> u8 {
    match pos.checked_sub(DICTIONARY_A.len()) {
        Some(pos) => data[pos],
        None => DICTIONARY_A[pos],
    }
}

/// Finds the longest match for the bytes at `start`, in the dictionary and in the bytes before
/// them. Returns the length and the distance, which is the smallest one for that length.
fn longest_match(json: &[u8], start: usize) -> Option<(usize, usize)> {
    let rest = &json[start..];
    let mut search = MatchSearch {
        wanted: &rest[..rest.len().min(MAX_MATCH)],
        best_length: MIN_MATCH - 1,
        best_distance: None,
    };
    // these are separate, as it is faster to search one slice than to look up where each byte is
    search.search(json, start, &[], 0);
    search.search(DICTIONARY_A, DICTIONARY_A.len(), json, start);
    Some((search.best_length, search.best_distance?))
}

/// The state of `longest_match`.
struct MatchSearch<'a> {
    /// The bytes to find, which are not more than `MAX_MATCH`.
    wanted: &'a [u8],
    best_length: usize,
    best_distance: Option<usize>,
}

impl MatchSearch<'_> {
    /// Looks for longer matches that start in `data[..end]`, from the last one to the first. A match
    /// can go on after `end`, and then into `after`. `end_distance` is the distance to `end`.
    fn search(&mut self, data: &[u8], end: usize, after: &[u8], end_distance: usize) {
        let mut pos = end;
        // There is nothing longer to find once all the bytes match
        while let Some(&next) = self.wanted.get(self.best_length) {
            // Most places do not have the byte that a longer match needs, so skip those quickly.
            // For the last places in the dictionary, that byte is in `after`, so try all of them.
            let found = match data.get(self.best_length..self.best_length + pos) {
                Some(bytes) => bytes.iter().rposition(|&byte| byte == next),
                None => pos.checked_sub(1),
            };
            let Some(found) = found else {
                return;
            };
            pos = found;
            let distance = end - pos + end_distance;
            if distance > MAX_DISTANCE {
                return;
            }

            let length = data[pos..]
                .iter()
                .chain(after)
                .zip(self.wanted)
                .take_while(|(byte, wanted)| byte == wanted)
                .count();
            if length > self.best_length {
                self.best_length = length;
                self.best_distance = Some(distance);
            }
        }
    }
}

/// The smallest length for a length symbol, counted from `FIRST_LENGTH_SYMBOL`, and the number of
/// extra bits after it. This is the table in section 3.2.5 of RFC 1951.
fn length_symbol(symbol: u32) -> (usize, u32) {
    match symbol {
        0..8 => (MIN_MATCH + symbol as usize, 0),
        28 => (MAX_MATCH, 0),
        _ => {
            let extra_bits = symbol / 4 - 1;
            let base = (4 + symbol % 4) << extra_bits;
            (MIN_MATCH + base as usize, extra_bits)
        }
    }
}

/// The smallest distance for a distance symbol, and the number of extra bits after it. This is the
/// other table in that section.
fn distance_symbol(symbol: u32) -> (usize, u32) {
    if symbol < 2 {
        return (1 + symbol as usize, 0);
    }
    let extra_bits = symbol / 2 - 1;
    let base = (2 + symbol % 2) << extra_bits;
    (1 + base as usize, extra_bits)
}

/// Finds the symbol for a length or distance, with the function that describes the symbols. Returns
/// the symbol, the number of extra bits and the value of those.
fn symbol_for(
    value: usize,
    num_symbols: u32,
    describe: impl Fn(u32) -> (usize, u32),
) -> (u32, u32, u32) {
    let mut symbol = num_symbols - 1;
    while symbol > 0 && describe(symbol).0 > value {
        symbol -= 1;
    }
    let (base, extra_bits) = describe(symbol);
    (symbol, extra_bits, (value - base) as u32)
}

/// Writes deflate data. Each byte is filled from the lowest bit.
struct BitWriter {
    out: Payload,
    /// The bits that are not in `out` yet, which are always less than 8.
    bits: u8,
    num_bits: u32,
}

impl BitWriter {
    /// This is not inlined, as the loops that call it would be unrolled to about 2 kB more code.
    #[inline(never)]
    fn bit(&mut self, bit: u32) -> Option<()> {
        self.bits |= ((bit & 1) as u8) << self.num_bits;
        self.num_bits += 1;
        if self.num_bits == 8 {
            push_bytes(&mut self.out, &[self.bits])?;
            self.bits = 0;
            self.num_bits = 0;
        }
        Some(())
    }

    /// Adds a number, from its lowest bit.
    fn bits(&mut self, value: u32, count: u32) -> Option<()> {
        (0..count).try_for_each(|shift| self.bit(value >> shift))
    }

    /// Adds a Huffman code, from its highest bit.
    fn code(&mut self, code: u32, count: u32) -> Option<()> {
        (0..count)
            .rev()
            .try_for_each(|shift| self.bit(code >> shift))
    }

    /// Adds the fixed Huffman code for a byte, a length or the end of the block. These are in
    /// section 3.2.6 of RFC 1951.
    fn symbol(&mut self, symbol: u32) -> Option<()> {
        match symbol {
            0..144 => self.code(0x30 + symbol, 8),
            144..256 => self.code(0x190 + symbol - 144, 9),
            256..280 => self.code(symbol - 256, 7),
            _ => self.code(0xC0 + symbol - 280, 8),
        }
    }

    /// Fills the last byte with zeros, and returns all of them.
    fn finish(mut self) -> Option<Payload> {
        if self.num_bits > 0 {
            push_bytes(&mut self.out, &[self.bits])?;
        }
        Some(self.out)
    }
}

/// Reads what `BitWriter` writes. Every read is checked against the end.
struct BitReader<'a> {
    data: &'a [u8],
    /// The position of the next bit.
    pos: usize,
}

impl<'a> BitReader<'a> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (self.pos % 8)) & 1;
        self.pos += 1;
        Some(u32::from(bit))
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |value, shift| Some(value | self.bit()? << shift))
    }

    fn code(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |code, _| Some(code << 1 | self.bit()?))
    }

    /// The symbol of a fixed Huffman code. It can be one of the 2 lengths that are not valid.
    fn symbol(&mut self) -> Option<u32> {
        let code = self.code(7)?;
        if code < 0x18 {
            return Some(256 + code);
        }
        let code = code << 1 | self.bit()?;
        match code {
            0x30..0xC0 => Some(code - 0x30),
            0xC0..0xC8 => Some(280 + code - 0xC0),
            _ => Some(144 + (code << 1 | self.bit()?) - 0x190),
        }
    }

    /// The bytes of a stored block, which start at the next whole byte with the length, and then
    /// the length with each bit inverted.
    fn stored(&mut self) -> Option<&'a [u8]> {
        self.pos = self.pos.next_multiple_of(8);
        let length = self.bits(16)?;
        if self.bits(16)? != length ^ 0xFFFF {
            return None;
        }
        let start = self.pos / 8;
        let end = start + length as usize;
        let bytes = self.data.get(start..end)?;
        self.pos = end * 8;
        Some(bytes)
    }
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
        let text_of = |payload: Json| {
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
        assert_eq!(text_of(encode(&[b'x'; 203]).unwrap()).len(), MAX_JSON_SIZE);
        assert!(encode(&[b'x'; 204]).is_none());
        assert!(encode(&[b'"'; 102]).is_none()); // an escaped quote takes 2 bytes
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
        let longest = "x".repeat(MAX_JSON_SIZE - empty);
        let json = encode(&longest, RosterStatus::Active).unwrap();
        assert_eq!(json.len(), MAX_JSON_SIZE);

        let too_long = "x".repeat(longest.len() + 1);
        assert_eq!(encode(&too_long, RosterStatus::Active), None);
    }

    /// Compresses this, checks that it decompresses to the same bytes, and returns its length
    fn compressed_len(json: &[u8]) -> usize {
        let compressed = compress_A(json).expect("fits");
        let compressed = &compressed.data[..compressed.len()];
        let out = decompress_A::<1000>(compressed).expect("valid");
        assert_eq!(&out.data[..out.len()], json);
        compressed.len()
    }

    /// Decompresses this to at most 20 bytes
    fn decompressed(data: &[u8]) -> Option<std::vec::Vec<u8>> {
        let out = decompress_A::<20>(data)?;
        Some(out.data[..out.len()].to_vec())
    }

    /// Random numbers that are the same in each run
    fn next_random(state: &mut u32) -> u32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        *state
    }

    const MSG_ID: u128 = 0x0f8b_3c1d_92e7_4a56_b0d4_7e19_c8a2_f635;

    /// The start of a display name, which is in the dictionary
    const NAME: &[u8] = b"Device ";

    #[test]
    fn test_dictionary() {
        // the dictionary has to change when the JSON does
        let without_values = |payload: Json| {
            std::string::String::from_utf8(payload.data[..payload.len()].to_vec())
                .unwrap()
                .replace(&std::format!("{MSG_ID:032x}"), "")
                .replace("1715788800000", "17")
                .replace(":3", ":")
        };
        let time = 1_715_788_800_000;
        let active = encode_roster(3, NAME, 3, time, RosterStatus::Active).unwrap();
        let chat = encode_chat(MSG_ID, 3, NAME, 3, time, b"").unwrap();
        let expected = std::format!(
            "departed\"}}{}{}",
            without_values(active),
            without_values(chat)
        );
        assert_eq!(std::str::from_utf8(DICTIONARY_A).unwrap(), expected);
    }

    #[test]
    fn test_compress_messages() {
        // the lengths are from a separate implementation in Python
        for (id, status, expected) in [
            (3, RosterStatus::Active, 30),
            (3, RosterStatus::Departed, 32),
            (u32::MAX, RosterStatus::Active, 39),
        ] {
            let name = std::format!("Device {id}");
            let json = encode_roster(id, name.as_bytes(), id, 1_798_761_600_123, status).unwrap();
            assert_eq!(compressed_len(&json.data[..json.len()]), expected);
        }

        for (text, expected) in [("", 63), ("Hello", 70), ("see you at the gate", 86)] {
            let text = text.as_bytes();
            let json = encode_chat(MSG_ID, 3, b"Device 3", 3, 1_798_761_600_123, text).unwrap();
            assert_eq!(compressed_len(&json.data[..json.len()]), expected);
        }
    }

    #[test]
    fn test_compress_other_bytes() {
        assert_eq!(compressed_len(b""), 2);
        compressed_len(&std::array::from_fn::<u8, 150, _>(|i| i as u8));
        compressed_len(&std::array::from_fn::<u8, 150, _>(|i| 255 - i as u8));
        // all the lengths of a match, and a match that copies itself
        for len in 0..=1000 {
            compressed_len(&std::vec![b'a'; len]);
        }
        // longer than `MAX_PAYLOAD_SIZE`, which is fine if the result is not
        compressed_len(&DICTIONARY_A.repeat(4));

        let mut state = 1;
        let random =
            std::array::from_fn::<u8, MAX_PAYLOAD_SIZE, _>(|_| next_random(&mut state) as u8);
        assert!(compress_A(&random).is_none());
    }

    #[test]
    fn test_symbols() {
        // the ends of the tables in RFC 1951, and some from the middle
        for (symbol, expected) in [(0, 3), (7, 10), (8, 11), (12, 19), (27, 227), (28, 258)] {
            assert_eq!(length_symbol(symbol).0, expected);
        }
        for (symbol, expected) in [(0, 1), (3, 4), (4, 5), (15, 193), (29, 24_577)] {
            assert_eq!(distance_symbol(symbol).0, expected);
        }
        // the symbol and extra bits always give the value again, and the bits are enough for it
        for (num, max, describe) in [
            (
                NUM_LENGTH_SYMBOLS,
                MAX_MATCH,
                length_symbol as fn(u32) -> (usize, u32),
            ),
            (NUM_DISTANCE_SYMBOLS, MAX_DISTANCE, distance_symbol),
        ] {
            for value in describe(0).0..=max {
                let (symbol, extra_bits, extra) = symbol_for(value, num, describe);
                assert_eq!(describe(symbol), (value - extra as usize, extra_bits));
                assert!(extra < 1 << extra_bits);
            }
        }
    }

    #[test]
    fn test_zlib() {
        let json = br#"{"user_id":3,"display_name":"Device 3","dev_id":3,"joined_at":1715788000000,"status":"active"}"#;
        // made by zlib with the same dictionary and `Z_FIXED`
        let from_zlib = b"\x43\xf2\x96\x31\x2e\x7f\x19\x23\x79\xcc\x18\xcd\x67\x86\xa6\xe6\x16\x16\x06\x60\x80\xc5\x93\x00";
        let out = decompress_A::<200>(from_zlib).unwrap();
        assert_eq!(&out.data[..out.len()], json);

        // what `compress_A` makes, which was decoded with zlib to check it
        let to_zlib = b"\x43\xf2\x96\x31\x2e\x7f\x19\x23\x79\x0c\xa8\x08\xc5\x67\x86\xa6\xe6\x16\x16\x06\x60\x80\xc5\x93\x00";
        let compressed = compress_A(json).unwrap();
        assert_eq!(&compressed.data[..compressed.len()], to_zlib);

        // a stored block, and several blocks with an empty stored one between them
        let stored = b"\x01\x05\x00\xfa\xffHello";
        assert_eq!(decompressed(stored).unwrap(), b"Hello");
        let blocks = b"\xf2\x48\xcd\xc9\xc9\x57\xf0\x00\x91\x00\x00\x00\x00\xff\xff\x83\x90\x00";
        assert_eq!(decompressed(blocks).unwrap(), b"Hello Hello Hello");
    }

    /// Deflate data with one fixed block that starts with what `add` writes
    fn fixed_block(add: impl Fn(&mut BitWriter) -> Option<()>) -> std::vec::Vec<u8> {
        let mut writer = BitWriter {
            out: Vec::new(0),
            bits: 0,
            num_bits: 0,
        };
        writer.bits(0b011, 3).unwrap();
        add(&mut writer).unwrap();
        writer.symbol(END_OF_BLOCK).unwrap();
        let out = writer.finish().unwrap();
        out.data[..out.len()].to_vec()
    }

    #[test]
    fn test_decompress_invalid() {
        for data in [
            b"".as_slice(),
            b"\x05\x00\x00\x00",           // dynamic Huffman codes
            b"\x07\x00\x00\x00",           // a block type that does not exist
            b"\x01\x05\x00\xfa\xfeHello",  // the lengths do not match
            b"\x01\x05\x00\xfa\xffHell",   // too short
            b"\x01\x05\x00\xfa\xffHello!", // something after it
            b"\x00\x05\x00\xfa\xffHello",  // no last block
        ] {
            assert!(decompressed(data).is_none(), "{data:x?}");
        }

        // a match that starts at the first byte of the dictionary, and one from before that
        let copy = |distance: usize| {
            fixed_block(|writer| {
                let (symbol, extra_bits, extra) =
                    symbol_for(distance, NUM_DISTANCE_SYMBOLS, distance_symbol);
                writer.symbol(FIRST_LENGTH_SYMBOL)?;
                writer.code(symbol, DISTANCE_SYMBOL_BITS)?;
                writer.bits(extra, extra_bits)
            })
        };
        assert_eq!(decompressed(&copy(DICTIONARY_A.len())).unwrap(), b"dep");
        assert!(decompressed(&copy(DICTIONARY_A.len() + 1)).is_none());
        assert!(decompressed(&copy(MAX_DISTANCE)).is_none());

        // the symbols that are not valid
        for symbol in [286, 287] {
            assert!(decompressed(&fixed_block(|writer| writer.symbol(symbol))).is_none());
        }
        for symbol in [30, 31] {
            let data = fixed_block(|writer| {
                writer.symbol(FIRST_LENGTH_SYMBOL)?;
                writer.code(symbol, DISTANCE_SYMBOL_BITS)
            });
            assert!(decompressed(&data).is_none());
        }
    }

    #[test]
    fn test_decompress_too_long() {
        for (len, fits) in [(20, true), (21, false), (1000, false)] {
            let compressed = compress_A(&std::vec![b'a'; len]).unwrap();
            let out = decompressed(&compressed.data[..compressed.len()]);
            assert_eq!(out.is_some(), fits, "{len}");
        }
        assert!(decompressed(b"\x01\x15\x00\xea\xffaaaaaaaaaaaaaaaaaaaaa").is_none());
    }

    #[test]
    fn test_decompress_does_not_panic() {
        let json = encode_chat(MSG_ID, 3, b"Device 3", 3, 1_798_761_600_123, b"Hello").unwrap();
        let compressed = compress_A(&json.data[..json.len()]).unwrap();
        let compressed = &compressed.data[..compressed.len()];
        for end in 0..compressed.len() {
            assert!(decompress_A::<200>(&compressed[..end]).is_none(), "{end}");
        }

        // these can be valid, as there is no checksum
        for bit in 0..compressed.len() * 8 {
            let mut changed = compressed.to_vec();
            changed[bit / 8] ^= 1 << (bit % 8);
            let _ = decompress_A::<200>(&changed);
        }
        let mut state = 1;
        for _ in 0..50_000 {
            let mut data: [u8; 40] = std::array::from_fn(|_| next_random(&mut state) as u8);
            data[0] = data[0] & !0b110 | 0b010; // a fixed block
            let _ = decompress_A::<200>(&data);
        }
    }

    /// A chat message with this text, encoded with this scheme
    fn chat_payload(scheme: Scheme, text: &[u8]) -> std::vec::Vec<u8> {
        let payload = encode_compressed_chat(scheme, MSG_ID, 3, b"Device 3", 4, 5, text).unwrap();
        payload.data[..payload.len()].to_vec()
    }

    /// A roster encoded with this scheme
    fn roster_payload(scheme: Scheme) -> std::vec::Vec<u8> {
        let status = RosterStatus::Active;
        let payload = encode_compressed_roster(scheme, 3, b"Device 3", 4, 5, status).unwrap();
        payload.data[..payload.len()].to_vec()
    }

    #[test]
    fn test_compressed_roster() {
        let plain = roster_payload(Scheme::J);
        let json = encode_roster(3, b"Device 3", 4, 5, RosterStatus::Active).unwrap();
        assert_eq!(plain, json.data[..json.len()]);

        let compressed = roster_payload(Scheme::A);
        assert_eq!(compressed[0], b'A');
        assert!(compressed.len() < plain.len() / 2);

        let expected = decode_roster(&plain);
        assert!(expected.is_some());
        for payload in [&plain, &compressed] {
            assert!(decode_compressed_roster(payload) == expected);
            for end in 0..payload.len() {
                assert!(decode_compressed_roster(&payload[..end]).is_none(), "{end}");
            }
        }
    }

    #[test]
    fn test_compressed_chat() {
        let plain = chat_payload(Scheme::J, b"Hello");
        let compressed = chat_payload(Scheme::A, b"Hello");
        assert_eq!(plain[0], b'{');
        assert_eq!(compressed[0], b'A');
        assert!(compressed.len() < plain.len() / 2);

        for payload in [&plain, &compressed] {
            let mut buffer = Vec::new(0);
            let chat = decode_compressed_chat(payload, &mut buffer).unwrap();
            assert_eq!((chat.user_id, chat.dev_id, chat.time_ms), (3, 4, 5));
            assert_eq!(chat.display_name, b"Device 3");
            assert_eq!(text_of(&chat).unwrap(), b"Hello");
            for end in 0..payload.len() {
                let mut buffer = Vec::new(0);
                assert!(
                    decode_compressed_chat(&payload[..end], &mut buffer).is_none(),
                    "{end}"
                );
            }
        }
    }

    #[test]
    fn test_compressed_invalid() {
        let is_refused = |payload: &[u8]| {
            let mut buffer = Vec::new(0);
            decode_compressed_chat(payload, &mut buffer).is_none()
                && decode_compressed_roster(payload).is_none()
        };
        for payload in [roster_payload(Scheme::A), chat_payload(Scheme::A, b"Hi")] {
            // without the version, and with every other one
            assert!(is_refused(&payload[1..]));
            for first in (0..=u8::MAX).filter(|first| ![b'A', b'{'].contains(first)) {
                let mut changed = payload.clone();
                changed[0] = first;
                assert!(is_refused(&changed), "{first}");
            }
        }

        // decompresses to more than the JSON can have
        let compressed = compress_A(&[b'x'; MAX_JSON_SIZE + 1]).unwrap();
        let payload = [&[VERSION_A], &compressed.data[..compressed.len()]].concat();
        assert!(is_refused(&payload));
    }

    #[test]
    fn test_compressed_too_long() {
        let encode = |scheme, id: u32, text: &[u8]| {
            let name = std::format!("Device {id}");
            let time = 1_715_788_800_000;
            let payload =
                encode_compressed_chat(scheme, MSG_ID, id, name.as_bytes(), id, time, text)?;
            // what can be sent can also be received
            let mut buffer = Vec::new(0);
            let payload = &payload.data[..payload.len()];
            let chat = decode_compressed_chat(payload, &mut buffer).unwrap();
            let received = &text[..text.len().min(MAX_CHAT_TEXT)];
            assert_eq!(text_of(&chat).unwrap(), received);
            Some(payload.len())
        };
        // without compression, the JSON has to fit in the payload
        assert_eq!(encode(Scheme::J, 3, &[b'x'; 46]), Some(MAX_PAYLOAD_SIZE));
        assert_eq!(encode(Scheme::J, 3, &[b'x'; 47]), None);
        // with it, the JSON has its own limit
        assert!(encode(Scheme::A, 3, &[b'x'; 203]).is_some());
        assert_eq!(encode(Scheme::A, 3, &[b'x'; 204]), None);

        // the longest text that can be entered fits, also with the longest ids
        let text = b"Running about ten minutes late, can you start without me and I will catch up \
            when I get there? Thanks. Also bring the spare battery and the blue cable from my desk";
        let text = &text[..MAX_CHAT_TEXT];
        assert!(encode(Scheme::A, 3, text).is_some());
        assert!(encode(Scheme::A, u32::MAX, text).is_some());
        // but not if nothing in it can be compressed
        let mut state = 1;
        let random: [u8; MAX_CHAT_TEXT] =
            std::array::from_fn(|_| b'A' + (next_random(&mut state) % 26) as u8);
        assert_eq!(encode(Scheme::A, u32::MAX, &random), None);
    }
}
