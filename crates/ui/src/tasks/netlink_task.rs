use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::moq;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::uart;
use nstd::vec::Vec;
use nstd::{debug, error, warn};

/// Structure representing the NetLink task.
pub struct NetLinkTask {}

/// Every TLV to or from NET starts with this.
pub(crate) const SYNC_WORD: [u8; 4] = *b"LINK";

/// Size of the tag and length that follow the sync word
const RX_HEADER_SIZE: usize = 6;

/// The most data kept from a TLV from NET. Longer values are skipped.
const MAX_RX_DATA: usize = moq::MAX_VALUE_SIZE;

/// The most TLVs handled each time the task runs. The rest wait in the UART receive ring
/// buffer, as sending more messages than the message queue can hold is a panic.
const MAX_TLVS_PER_RUN: usize = 4;

/// No TLV from NET is this long, so a longer length means the header is garbage.
const MAX_TLV_LEN: u32 = 255;

/// Tags of the TLVs from NET.
const TAG_AUDIO_FRAME: u16 = 113; // variable length, not handled yet
const TAG_WIFI_STATUS: u16 = 114; // 1 byte, 0 or 1
const TAG_MOQ_RELAY_STATUS: u16 = 115; // 1 byte, 0 or 1
// The other MoQ messages are in moq.rs
const TAG_CURRENT_TIME: u16 = 119; // 8 bytes, ms since 1970

/// Enum representing different types of NetLink messages.
#[allow(dead_code)] // TODO - remove once something uses this
pub enum NetLinkMessage {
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

/// Which part of a TLV the next byte belongs to.
#[derive(Copy, Clone)]
enum RxState {
    /// Looking for the sync word, with this many bytes of it matched.
    Sync(usize),
    /// Reading the tag and length, with this many bytes of them read.
    Header(usize),
    /// Reading the value, with this many bytes of it read.
    Value(u32),
}

pub struct Data {
    state: RxState,
    rx_header: [u8; RX_HEADER_SIZE],
    rx_data: [u8; MAX_RX_DATA],
}

impl Data {
    /// Creates a new `Data` instance that is waiting for a sync word.
    pub const fn new() -> Self {
        Data {
            state: RxState::Sync(0),
            rx_header: [0; RX_HEADER_SIZE],
            rx_data: [0; MAX_RX_DATA],
        }
    }

    /// The tag and length of the TLV being received. They are big endian,
    /// as on the MGMT link.
    fn header(&self) -> (u16, u32) {
        let [t0, t1, l0, l1, l2, l3] = self.rx_header;
        (
            u16::from_be_bytes([t0, t1]),
            u32::from_be_bytes([l0, l1, l2, l3]),
        )
    }

    /// Takes the next byte received from the NET CPU. When it completes a TLV,
    /// the TLV is parsed and passed on to the other tasks, and this returns true.
    fn receive(&mut self, byte: u8, msg: &mut crate::mpsc::Sender<Msg>) -> bool {
        match self.state {
            RxState::Sync(matched) => {
                self.state = if byte != SYNC_WORD[matched] {
                    // this byte may be the start of the real sync word
                    RxState::Sync(usize::from(byte == SYNC_WORD[0]))
                } else if matched + 1 < SYNC_WORD.len() {
                    RxState::Sync(matched + 1)
                } else {
                    RxState::Header(0)
                };
            }
            RxState::Header(count) => {
                self.rx_header[count] = byte;
                if count + 1 < RX_HEADER_SIZE {
                    self.state = RxState::Header(count + 1);
                    return false;
                }
                let (tag, len) = self.header();
                if len > MAX_TLV_LEN {
                    error!("NetLink tag={} has bad length {}", tag, len);
                    self.state = RxState::Sync(0);
                } else if len == 0 {
                    self.state = RxState::Sync(0);
                    parse_tlv(tag, len, &self.rx_data, msg);
                    return true;
                } else {
                    self.state = RxState::Value(0);
                }
            }
            RxState::Value(count) => {
                if let Some(slot) = self.rx_data.get_mut(count as usize) {
                    *slot = byte;
                }
                let (tag, len) = self.header();
                if count + 1 < len {
                    self.state = RxState::Value(count + 1);
                } else {
                    self.state = RxState::Sync(0);
                    parse_tlv(tag, len, &self.rx_data, msg);
                    return true;
                }
            }
        }
        false
    }
}

/// Parse one complete TLV received from the NET CPU and pass it on to the other
/// tasks. A TLV with the wrong length or an invalid value is dropped.
///
/// Only the first `len` bytes of `rx_data` belong to this TLV, and of a value
/// that is longer than `rx_data`, only the start is in it.
fn parse_tlv(
    tag: u16,
    len: u32,
    rx_data: &[u8; MAX_RX_DATA],
    msg: &mut crate::mpsc::Sender<Msg>,
) {
    // The slice patterns also check that the length is right for the tag.
    match (tag, rx_data.get(..len as usize)) {
        (TAG_WIFI_STATUS, Some(&[connected])) if connected <= 1 => {
            debug!("NetLink wifi status {}", connected);
            msg.send(Msg::WifiStatus(connected == 1));
        }
        (TAG_MOQ_RELAY_STATUS, Some(&[ready])) if ready <= 1 => {
            debug!("NetLink moq relay status {}", ready);
            msg.send(Msg::MoqRelayStatus(ready == 1));
        }
        (TAG_CURRENT_TIME, Some(&[a, b, c, d, e, f, g, h])) => {
            let unix_ms = u64::from_be_bytes([a, b, c, d, e, f, g, h]);
            msg.send(Msg::CurrentTime { unix_ms });
        }
        (TAG_WIFI_STATUS | TAG_MOQ_RELAY_STATUS | TAG_CURRENT_TIME, _) => {
            error!("NetLink invalid data for tag={} len={}", tag, len);
        }
        (moq::TAG_MOQ_CHANNEL_STATUS | moq::TAG_MOQ_GOT_OBJECT | moq::TAG_MOQ_OBJECT, value) => {
            match value.and_then(|value| moq::decode(tag, value)) {
                Some(message) => msg.send(message),
                None => error!("NetLink invalid data for tag={} len={}", tag, len),
            }
        }
        // TODO play the audio
        (TAG_AUDIO_FRAME, _) => {
            warn!("NetLink audio frame - not implemented");
        }
        _ => {
            warn!("NetLink unknown tag={} len={}", tag, len);
        }
    }
}

/// Information about the NetLink task.
const NETLINK_TASK_INFO: TaskInfo = TaskInfo {
    name: b"NetLink_",
    // The UART receive ring buffer takes about 11 ms to fill up
    run_every_us: 10_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 1000, // decoding a MoqObject takes about 820
};

pub fn recv(
    msg: &Msg,
    sender: &mut crate::mpsc::Sender<Msg>,
    _bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    let _data = &mut task_data.netlink;

    match msg {
        Msg::EncTxtMsgOut {
            object_id,
            group_id,
            track_alias,
            key_id,
            enc_text,
            auth_tag,
        } => {
            let _ = enc_text;

            // Just echo the message back

            let mut txt = Vec::<u8, 160>::new(0);
            txt.push(b'H');
            txt.push(b'i');

            let msg = Msg::EncTxtMsgIn {
                object_id: *object_id,
                group_id: *group_id,
                track_alias: *track_alias,
                key_id: *key_id,
                enc_text: txt,
                auth_tag: *auth_tag,
            };
            sender.send(msg);
        }
        _ => {}
    }
}

impl Task for NetLinkTask {
    /// Method to execute the NetLink task.
    /// Reads what has arrived from the NET CPU and passes it on to the other tasks.
    fn run(
        &self,
        msg: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        // only what is waiting now, so this can not run forever
        let mut tlvs = 0;
        for _ in 0..uart::available2() {
            if task_data.netlink.receive(uart::read2(), msg) {
                tlvs += 1;
                if tlvs == MAX_TLVS_PER_RUN {
                    break;
                }
            }
        }
    }

    /// Returns the information about the NetLink task.
    fn info(&self) -> &'static TaskInfo {
        &NETLINK_TASK_INFO
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::mpsc;

    #[test]
    fn test_receive() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut data = Data::new();

        // Returns the only message sent to the other tasks while receiving `bytes`
        let mut receive = |bytes: &[u8]| {
            for byte in bytes {
                data.receive(*byte, &mut sender);
            }
            let msg = receiver.recv();
            assert!(receiver.recv() == Msg::None);
            msg
        };

        assert!(receive(b"LINK\0\x72\0\0\0\x01\x01") == Msg::WifiStatus(true));
        assert!(receive(b"LINK\0\x72\0\0\0\x01\x00") == Msg::WifiStatus(false));
        assert!(receive(b"LINK\0\x73\0\0\0\x01\x01") == Msg::MoqRelayStatus(true));
        assert!(receive(b"LINK\0\x73\0\0\0\x01\x00") == Msg::MoqRelayStatus(false));

        // a TLV can arrive in pieces
        assert!(receive(b"LIN") == Msg::None);
        assert!(receive(b"K\0\x72\0\0") == Msg::None);
        assert!(receive(b"\0\x01\x01") == Msg::WifiStatus(true));

        // noise before the sync word is skipped
        assert!(receive(b"xxLILINK\0\x73\0\0\0\x01\x01") == Msg::MoqRelayStatus(true));

        // every byte of the time is different
        let unix_ms = 0x0102030405060708;
        let time = b"LINK\0\x77\0\0\0\x08\x01\x02\x03\x04\x05\x06\x07\x08";
        assert!(receive(time) == Msg::CurrentTime { unix_ms });
        assert!(receive(b"LINK\0\x77\0\0\0\x07\x01\x02\x03\x04\x05\x06\x07") == Msg::None);
        assert!(receive(b"LINK\0\x77\0\0\0\x09\x01\x02\x03\x04\x05\x06\x07\x08\x09") == Msg::None);

        // bad values and lengths are dropped
        assert!(receive(b"LINK\0\x72\0\0\0\x01\x02") == Msg::None);
        assert!(receive(b"LINK\0\x72\0\0\0\x02\x01\x01") == Msg::None);
        assert!(receive(b"LINK\0\x72\0\0\0\0") == Msg::None);

        // other TLVs are skipped, even if their value looks like a TLV
        let audio = b"LINK\0\x71\0\0\0\x0BLINK\0\x72\0\0\0\x01\x01";
        assert!(receive(audio) == Msg::None);
        assert!(receive(b"LINK\0\x72\0\0\0\x01\x01") == Msg::WifiStatus(true));

        // MoQ messages, with a group id and object id where every byte is different
        assert!(
            receive(b"LINK\0\x74\0\0\0\x03\x01\x02\x02")
                == Msg::MoqChannelStatus {
                    channel_id: 0x0102,
                    state: moq::MoqChannelState::Ready,
                }
        );
        let id = b"\x01\x02\x11\x12\x13\x14\x15\x16\x17\x18\x21\x22\x23\x24\x25\x26\x27\x28";
        let mut got = [0; 28];
        got[..10].copy_from_slice(b"LINK\0\x75\0\0\0\x12");
        got[10..].copy_from_slice(id);
        assert!(
            receive(&got)
                == Msg::MoqGotObject {
                    channel_id: 0x0102,
                    group_id: 0x1112131415161718,
                    object_id: 0x2122232425262728,
                }
        );
        let mut object = [b'p'; 228]; // the longest payload
        object[..10].copy_from_slice(b"LINK\0\x76\0\0\0\xDA");
        object[10..28].copy_from_slice(id);
        let Msg::MoqObject {
            channel_id,
            group_id,
            object_id,
            payload,
        } = receive(&object)
        else {
            panic!("no object");
        };
        assert_eq!(channel_id, 0x0102);
        assert_eq!(group_id, 0x1112131415161718);
        assert_eq!(object_id, 0x2122232425262728);
        assert_eq!(payload.data[..payload.len()], [b'p'; 200]);
        // bad state, and an object id that is cut short
        assert!(receive(b"LINK\0\x74\0\0\0\x03\x01\x02\x04") == Msg::None);
        assert!(receive(b"LINK\0\x75\0\0\0\x02\x01\x02") == Msg::None);

        // a garbage length must not swallow what follows
        assert!(receive(b"LINK\0\x72\xFF\xFF\xFF\xFF") == Msg::None);
        assert!(receive(b"LINK\0\x73\0\0\0\x01\x01") == Msg::MoqRelayStatus(true));

        mpsc::init(); // clean up after test
    }
}
