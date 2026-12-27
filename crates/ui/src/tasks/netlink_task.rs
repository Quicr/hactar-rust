use super::{Task, TaskData};
use crate::metrics::Metrics;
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
const MAX_RX_DATA: usize = 1;

/// No TLV from NET is this long, so a longer length means the header is garbage.
const MAX_TLV_LEN: u32 = 255;

/// Tags of the TLVs from NET.
const TAG_AUDIO_FRAME: u16 = 113; // variable length, not handled yet
const TAG_WIFI_STATUS: u16 = 114; // 1 byte, 0 or 1
const TAG_MOQ_STATUS: u16 = 115; // 1 byte, 0 or 1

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
    /// the TLV is parsed and passed on to the other tasks.
    fn receive(&mut self, byte: u8, msg: &mut crate::mpsc::Sender<Msg>) {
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
                    return;
                }
                let (tag, len) = self.header();
                if len > MAX_TLV_LEN {
                    error!("NetLink tag={} has bad length {}", tag, len);
                    self.state = RxState::Sync(0);
                } else if len == 0 {
                    self.state = RxState::Sync(0);
                    parse_tlv(tag, len, &self.rx_data, msg);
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
                }
            }
        }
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
        (TAG_MOQ_STATUS, Some(&[ready])) if ready <= 1 => {
            debug!("NetLink moq status {}", ready);
            msg.send(Msg::MoqStatus(ready == 1));
        }
        (TAG_WIFI_STATUS | TAG_MOQ_STATUS, _) => {
            error!("NetLink invalid data for tag={} len={}", tag, len);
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
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 500,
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
        for _ in 0..uart::available2() {
            task_data.netlink.receive(uart::read2(), msg);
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
        assert!(receive(b"LINK\0\x73\0\0\0\x01\x01") == Msg::MoqStatus(true));
        assert!(receive(b"LINK\0\x73\0\0\0\x01\x00") == Msg::MoqStatus(false));

        // a TLV can arrive in pieces
        assert!(receive(b"LIN") == Msg::None);
        assert!(receive(b"K\0\x72\0\0") == Msg::None);
        assert!(receive(b"\0\x01\x01") == Msg::WifiStatus(true));

        // noise before the sync word is skipped
        assert!(receive(b"xxLILINK\0\x73\0\0\0\x01\x01") == Msg::MoqStatus(true));

        // bad values and lengths are dropped
        assert!(receive(b"LINK\0\x72\0\0\0\x01\x02") == Msg::None);
        assert!(receive(b"LINK\0\x72\0\0\0\x02\x01\x01") == Msg::None);
        assert!(receive(b"LINK\0\x72\0\0\0\0") == Msg::None);

        // other TLVs are skipped, even if their value looks like a TLV
        let audio = b"LINK\0\x71\0\0\0\x0BLINK\0\x72\0\0\0\x01\x01";
        assert!(receive(audio) == Msg::None);
        assert!(receive(b"LINK\0\x72\0\0\0\x01\x01") == Msg::WifiStatus(true));

        // a garbage length must not swallow what follows
        assert!(receive(b"LINK\0\x72\xFF\xFF\xFF\xFF") == Msg::None);
        assert!(receive(b"LINK\0\x73\0\0\0\x01\x01") == Msg::MoqStatus(true));

        mpsc::init(); // clean up after test
    }
}
