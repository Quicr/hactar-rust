use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::uart;
use nstd::vec::Vec;
use nstd::{debug, error, info, warn};

/// Structure representing the MgmtLink task.
pub struct MgmtLinkTask {}

/// Every TLV to or from MGMT starts with this.
const SYNC_WORD: [u8; 4] = *b"LINK";

/// The max size od data in a TLV from MGMT
const MAX_RX_DATA: usize = 16;

/// Size of the SFrame key, an AES-128 key
const SFRAME_KEY_SIZE: usize = 16;

/// The hardware versions that a set version request can set
const VALID_VERSIONS: core::ops::RangeInclusive<u16> = 12..=200;

/// Size of the extra random value
const EXTRA_RANDOM_SIZE: usize = 16;

// The set requests for these have to fit in rx_data
const _: () = assert!(SFRAME_KEY_SIZE <= MAX_RX_DATA);
const _: () = assert!(EXTRA_RANDOM_SIZE <= MAX_RX_DATA);

/// Size of the sync, tag and length at the start of a TLV from MGMT
const RX_HEADER_SIZE: usize = 10;

/// Tags of the TLVs from MGMT.
const TAG_PING: u16 = 0x20; // any data
const TAG_GET_VERSION: u16 = 34; // no data
const TAG_SET_VERSION: u16 = 35; // 4 bytes, big endian u32 in VALID_VERSIONS
const TAG_GET_SFRAME_KEY: u16 = 0x24; // no data
const TAG_SET_SFRAME_KEY: u16 = 0x25; // SFRAME_KEY_SIZE bytes
const TAG_BATTERY_LEVEL: u16 = 59; // 1 byte, 0 to 100
const TAG_USB_CONNECTED: u16 = 60; // 1 byte, 0 or 1
const TAG_GET_DEVICE_ID: u16 = 0x3D; // no data
const TAG_SET_DEVICE_ID: u16 = 0x3E; // 4 bytes, big endian u32
const TAG_GET_EXTRA_RANDOM: u16 = 0x3F; // no data
const TAG_SET_EXTRA_RANDOM: u16 = 0x40; // EXTRA_RANDOM_SIZE bytes

/// Tags of the TLVs sent to MGMT.
const TAG_PONG: u16 = 0x30; // the data from the ping
const TAG_VERSION: u16 = 0x32; // 4 bytes, big endian u32
const TAG_SFRAME_KEY: u16 = 0x33; // SFRAME_KEY_SIZE bytes
const TAG_ACK: u16 = 0x34; // no data
const TAG_ERROR: u16 = 0x35; // text
const TAG_DEVICE_ID: u16 = 0x42; // 4 bytes, big endian u32
const TAG_EXTRA_RANDOM: u16 = 0x43; // EXTRA_RANDOM_SIZE bytes

// The UART has to be able to hold a whole TLV, as the header and the value are
// each only read once all of their bytes have arrived.
const _: () = assert!(
    uart::rx_capacity1() >= RX_HEADER_SIZE + MAX_RX_DATA,
    "USART1 receive ring buffer is too small for a TLV with MAX_RX_DATA bytes"
);

/// Enum representing different types of MgmtLink messages.
#[derive(Copy, Clone, PartialEq, Eq)]
enum MgmtLinkMessage {
    None,
    /// Reply to a ping, with the same data as the ping.
    OutPong {
        data: Vec<u8, MAX_RX_DATA>,
    },
    /// Hardware version, the reply to a get version request.
    OutVersion {
        version: u16,
    },
    /// SFrame key, the reply to a get SFrame key request.
    OutSframeKey {
        key: [u8; SFRAME_KEY_SIZE],
    },
    /// Device ID, the reply to a get device ID request.
    OutDeviceId {
        device_id: u32,
    },
    /// Extra random value, the reply to a get extra random request.
    OutExtraRandom {
        extra_random: [u8; EXTRA_RANDOM_SIZE],
    },
    /// A request that has no other reply was done.
    OutAck,
    /// A request failed, with a short text that says why.
    OutError {
        reason: &'static [u8],
    },
}

pub struct Data {
    /// Bytes read from the UART. Statically allocated as part of `TaskData`.
    rx_sync: [u8; 4], //
    rx_tag: [u8; 2],
    rx_len: [u8; 4],
    have_heder: bool,
    rx_data: [u8; MAX_RX_DATA],
}

impl Data {
    /// Creates a new `Data` instance with an empty buffer.
    pub const fn new() -> Self {
        Data {
            rx_sync: [0; 4],
            rx_tag: [0; 2],
            rx_len: [0; 4],
            have_heder: false,
            rx_data: [0; MAX_RX_DATA],
        }
    }
}

/// Information about the MgmtLink task.
const MGMTLINK_TASK_INFO: TaskInfo = TaskInfo {
    name: b"MgmtLink",
    run_every_us: 100_000,
    time_budget_us: 15_000,
    mem_budget_bytes: 500,
};

pub fn recv(
    msg: &Msg,
    _sender: &mut crate::mpsc::Sender<Msg>,
    _bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    let _data = &mut task_data.mgmtlink;

    match msg {
        Msg::MgmtPing => {
            // this message has no data to send back
            send(MgmtLinkMessage::OutPong { data: Vec::new(0) });
        }
        _ => {}
    }
}

/// Queue a message to be sent to MGMT CPU
///
/// The UART to the MGMT CPU is shared with the console, so do not call this
/// from an interrupt handler: it could end up in the middle of a log line.
fn send(message: MgmtLinkMessage) {
    match message {
        MgmtLinkMessage::OutVersion { version } => {
            write_tlv(TAG_VERSION, &u32::from(version).to_be_bytes());
        }
        MgmtLinkMessage::OutSframeKey { key } => write_tlv(TAG_SFRAME_KEY, &key),
        MgmtLinkMessage::OutDeviceId { device_id } => {
            write_tlv(TAG_DEVICE_ID, &device_id.to_be_bytes());
        }
        MgmtLinkMessage::OutExtraRandom { extra_random } => {
            write_tlv(TAG_EXTRA_RANDOM, &extra_random);
        }
        MgmtLinkMessage::OutAck => write_tlv(TAG_ACK, &[]),
        MgmtLinkMessage::OutError { reason } => write_tlv(TAG_ERROR, reason),
        MgmtLinkMessage::OutPong { data } => write_tlv(TAG_PONG, &data.data[..data.len()]),
        MgmtLinkMessage::None => {}
    }
}

/// Writes one TLV to the UART: sync word, tag, length and then the value.
fn write_tlv(tag: u16, value: &[u8]) {
    let tag = tag.to_be_bytes();
    let len = (value.len() as u32).to_be_bytes();
    for part in [&SYNC_WORD[..], &tag, &len, value] {
        for byte in part {
            uart::write1(*byte);
        }
    }
}

/// Parse one complete TLV received from the MGMT CPU and pass it on to the
/// other tasks. A TLV with the wrong length or an invalid value is dropped.
///
/// Returns the reply to send to the MGMT CPU, or `MgmtLinkMessage::None` if
/// there is none.
///
/// Only the first `len` bytes of `rx_data` belong to this TLV, the rest is left
/// over from earlier ones.
fn parse_tlv(
    tag: u16,
    len: u32,
    rx_data: &[u8; MAX_RX_DATA],
    sender: &mut crate::mpsc::Sender<Msg>,
    info: &bsp::info::Info,
) -> MgmtLinkMessage {
    let Some(value) = rx_data.get(..len as usize) else {
        error!("MgmtLink tag={} has bad length {}", tag, len);
        return MgmtLinkMessage::None;
    };

    // The slice patterns also check that the length is right for the tag.
    match (tag, value) {
        (TAG_PING, _) => {
            // MGMT checks that it gets the same data back
            let mut data = Vec::new(0);
            for byte in value {
                data.push(*byte);
            }
            MgmtLinkMessage::OutPong { data }
        }
        (TAG_BATTERY_LEVEL, &[percent]) if percent <= 100 => {
            sender.send(Msg::BatteryLevel { percent });
            MgmtLinkMessage::None
        }
        (TAG_USB_CONNECTED, &[connected]) if connected <= 1 => {
            sender.send(Msg::UsbConnected(connected == 1));
            MgmtLinkMessage::None
        }
        (TAG_GET_VERSION, &[]) => match info.get_hardware_version() {
            Ok(version) => MgmtLinkMessage::OutVersion { version },
            Err(_) => {
                error!("MgmtLink could not read hardware version from EEPROM");
                MgmtLinkMessage::OutError { reason: b"eeprom" }
            }
        },
        (TAG_SET_VERSION, &[a, b, c, d]) => {
            let version = u32::from_be_bytes([a, b, c, d]);
            // The EEPROM only has space for a u16
            let version = match u16::try_from(version) {
                Ok(version) if VALID_VERSIONS.contains(&version) => version,
                _ => {
                    error!("MgmtLink hardware version {} is out of range", version);
                    return MgmtLinkMessage::OutError { reason: b"version" };
                }
            };
            if info.set_hardware_version(version).is_err() {
                error!("MgmtLink could not write hardware version to EEPROM");
                return MgmtLinkMessage::OutError { reason: b"eeprom" };
            }
            info!("MgmtLink set hardware version {}", version);
            MgmtLinkMessage::OutAck
        }
        // The key is the secret key in the EEPROM. Never log it.
        (TAG_GET_SFRAME_KEY, &[]) => match info.get_secret_key() {
            Ok(key) => MgmtLinkMessage::OutSframeKey {
                key: key.to_be_bytes(),
            },
            Err(_) => {
                error!("MgmtLink could not read SFrame key from EEPROM");
                MgmtLinkMessage::OutError { reason: b"eeprom" }
            }
        },
        (TAG_SET_SFRAME_KEY, value) if value.len() == SFRAME_KEY_SIZE => {
            let mut key = [0; SFRAME_KEY_SIZE];
            key.copy_from_slice(value);
            // big endian, so the EEPROM holds the bytes in the order received
            if info.set_secret_key(u128::from_be_bytes(key)).is_err() {
                error!("MgmtLink could not write SFrame key to EEPROM");
                return MgmtLinkMessage::OutError { reason: b"eeprom" };
            }
            info!("MgmtLink set SFrame key");
            MgmtLinkMessage::OutAck
        }
        (TAG_GET_DEVICE_ID, &[]) => match info.get_device_id() {
            Ok(device_id) => MgmtLinkMessage::OutDeviceId { device_id },
            Err(_) => {
                error!("MgmtLink could not read device ID from EEPROM");
                MgmtLinkMessage::OutError { reason: b"eeprom" }
            }
        },
        (TAG_SET_DEVICE_ID, &[a, b, c, d]) => {
            // big endian, so the EEPROM holds the bytes in the order received
            let device_id = u32::from_be_bytes([a, b, c, d]);
            if info.set_device_id(device_id).is_err() {
                error!("MgmtLink could not write device ID to EEPROM");
                return MgmtLinkMessage::OutError { reason: b"eeprom" };
            }
            info!("MgmtLink set device ID {}", device_id);
            MgmtLinkMessage::OutAck
        }
        // This is part of the seed of the random number generator. Never log it.
        (TAG_GET_EXTRA_RANDOM, &[]) => match info.get_extra_random() {
            Ok(extra_random) => MgmtLinkMessage::OutExtraRandom {
                extra_random: extra_random.to_be_bytes(),
            },
            Err(_) => {
                error!("MgmtLink could not read extra random from EEPROM");
                MgmtLinkMessage::OutError { reason: b"eeprom" }
            }
        },
        // The random number generator only uses the new value after a restart
        (TAG_SET_EXTRA_RANDOM, value) if value.len() == EXTRA_RANDOM_SIZE => {
            let mut extra_random = [0; EXTRA_RANDOM_SIZE];
            extra_random.copy_from_slice(value);
            // big endian, so the EEPROM holds the bytes in the order received
            let extra_random = u128::from_be_bytes(extra_random);
            if info.set_extra_random(extra_random).is_err() {
                error!("MgmtLink could not write extra random to EEPROM");
                return MgmtLinkMessage::OutError { reason: b"eeprom" };
            }
            info!("MgmtLink set extra random");
            MgmtLinkMessage::OutAck
        }
        (
            TAG_GET_VERSION | TAG_SET_VERSION | TAG_GET_SFRAME_KEY | TAG_SET_SFRAME_KEY
            | TAG_GET_DEVICE_ID | TAG_SET_DEVICE_ID | TAG_GET_EXTRA_RANDOM | TAG_SET_EXTRA_RANDOM,
            _,
        ) => {
            error!("MgmtLink invalid length for tag={} len={}", tag, len);
            MgmtLinkMessage::OutError { reason: b"length" }
        }
        (TAG_BATTERY_LEVEL | TAG_USB_CONNECTED, _) => {
            error!("MgmtLink invalid data for tag={} len={}", tag, len);
            MgmtLinkMessage::None
        }
        _ => {
            warn!("MgmtLink unknown tag={} len={}", tag, len);
            MgmtLinkMessage::None
        }
    }
}

impl Task for MgmtLinkTask {
    /// Method to execute the MgmtLink task.
    /// Checks for a message from the MGMT CPU and passes it on to the other tasks.
    fn run(
        &self,
        sender: &mut crate::mpsc::Sender<Msg>,
        bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        // read any messages from the MGMT CPU
        let available = uart::available1();
        if (available >= RX_HEADER_SIZE) && (task_data.mgmtlink.have_heder == false) {
            // read 4 bytes in sync
            let received = &mut task_data.mgmtlink.rx_sync;
            for byte in received.iter_mut() {
                *byte = uart::read1();
            }
            //debug!("MgmtLink received sync {}", task_data.mgmtlink.rx_sync );

            if task_data.mgmtlink.rx_sync != SYNC_WORD {
                // Lost our place in the stream, so drop everything received so
                // far and look for a header again in the next bytes to arrive.
                error!("MgmtLink bad sync word, flushing receive buffer");
                uart::flush_rx1();
            } else {
                // read 2 bytes into tag
                let received = &mut task_data.mgmtlink.rx_tag;
                for byte in received.iter_mut() {
                    *byte = uart::read1();
                }

                // read 4 bytes into len
                let received = &mut task_data.mgmtlink.rx_len;
                for byte in received.iter_mut() {
                    *byte = uart::read1();
                }

                let _tag: u16 = u16::from_be_bytes(task_data.mgmtlink.rx_tag);
                let len: u32 = u32::from_be_bytes(task_data.mgmtlink.rx_len);

                //debug!("MgmtLink received Tag {} len={}", tag, len );
                if len as usize > MAX_RX_DATA {
                    // The value would not fit in rx_data
                    error!("MgmtLink length {} too long, flushing receive buffer", len);
                    uart::flush_rx1();
                } else {
                    task_data.mgmtlink.have_heder = true;
                }
            }
        }

        if task_data.mgmtlink.have_heder {
            let len: u32 = u32::from_be_bytes(task_data.mgmtlink.rx_len);
            let available = uart::available1();
            if available >= len as usize {
                assert!(task_data.mgmtlink.rx_data.len() >= len as usize);
                let received = &mut task_data.mgmtlink.rx_data[0..len as usize];
                for byte in received.iter_mut() {
                    *byte = uart::read1();
                }

                let tag: u16 = u16::from_be_bytes(task_data.mgmtlink.rx_tag);

                debug!("MgmtLink received tag={} len={}", tag, len);
                task_data.mgmtlink.have_heder = false;

                let reply = parse_tlv(tag, len, &task_data.mgmtlink.rx_data, sender, &bsp.info);
                send(reply);
            }
        }
    }

    /// Returns the information about the MgmtLink task.
    fn info(&self) -> &'static TaskInfo {
        &MGMTLINK_TASK_INFO
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::mpsc;

    #[test]
    fn test_parse_tlv() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let info = bsp::info::Info::new();

        // Returns the message sent to the other tasks and the reply to MGMT.
        let mut parse = |tag: u16, value: &[u8]| {
            // bytes after the value are left over from earlier TLVs
            let mut rx_data = [0xFF; MAX_RX_DATA];
            rx_data[..value.len()].copy_from_slice(value);
            let reply = parse_tlv(tag, value.len() as u32, &rx_data, &mut sender, &info);
            let msg = receiver.recv();
            assert!(receiver.recv() == Msg::None);
            (msg, reply)
        };
        let sent = |msg: Msg| (msg, MgmtLinkMessage::None);
        let failed = |reason: &'static [u8]| (Msg::None, MgmtLinkMessage::OutError { reason });

        // the reply to a ping has the same data, and nothing from earlier TLVs
        for ping in [&b""[..], b"hello", &[7; MAX_RX_DATA]] {
            let (msg, reply) = parse(0x20, ping);
            assert!(msg == Msg::None);
            let MgmtLinkMessage::OutPong { data } = reply else {
                panic!("no pong");
            };
            assert_eq!(&data.data[..data.len()], ping);
        }

        assert!(parse(59, &[0]) == sent(Msg::BatteryLevel { percent: 0 }));
        assert!(parse(59, &[100]) == sent(Msg::BatteryLevel { percent: 100 }));
        assert!(parse(59, &[101]) == sent(Msg::None));
        assert!(parse(59, &[]) == sent(Msg::None));
        assert!(parse(59, &[1, 2]) == sent(Msg::None));

        assert!(parse(60, &[0]) == sent(Msg::UsbConnected(false)));
        assert!(parse(60, &[1]) == sent(Msg::UsbConnected(true)));
        assert!(parse(60, &[2]) == sent(Msg::None));
        assert!(parse(60, &[]) == sent(Msg::None));

        // The simulator has no EEPROM, so valid requests get as far as that.
        assert!(parse(34, &[]) == failed(b"eeprom"));
        assert!(parse(34, &[1]) == failed(b"length"));
        assert!(parse(35, &[0, 0, 0, 19]) == failed(b"eeprom"));
        assert!(parse(35, &[0, 0, 0, 12]) == failed(b"eeprom"));
        assert!(parse(35, &[0, 0, 0, 200]) == failed(b"eeprom"));
        assert!(parse(35, &[0, 0, 0, 0]) == failed(b"version"));
        assert!(parse(35, &[0, 0, 0, 11]) == failed(b"version"));
        assert!(parse(35, &[0, 0, 0, 201]) == failed(b"version"));
        // 19 in the low bits must not hide that the rest is too big
        assert!(parse(35, &[0, 0, 1, 19]) == failed(b"version"));
        assert!(parse(35, &[0, 1, 0, 19]) == failed(b"version"));
        assert!(parse(35, &[0, 1, 0, 0]) == failed(b"version"));
        assert!(parse(35, &[0, 19]) == failed(b"length"));

        assert!(parse(0x24, &[]) == failed(b"eeprom"));
        assert!(parse(0x24, &[1]) == failed(b"length"));
        assert!(parse(0x25, &[7; 16]) == failed(b"eeprom"));
        assert!(parse(0x25, &[7; 15]) == failed(b"length"));
        assert!(parse(0x25, &[]) == failed(b"length"));

        assert!(parse(0x3D, &[]) == failed(b"eeprom"));
        assert!(parse(0x3D, &[1]) == failed(b"length"));
        assert!(parse(0x3E, &[1, 2, 3, 4]) == failed(b"eeprom"));
        assert!(parse(0x3E, &[1, 2, 3]) == failed(b"length"));
        assert!(parse(0x3E, &[1, 2, 3, 4, 5]) == failed(b"length"));
        assert!(parse(0x3E, &[]) == failed(b"length"));

        assert!(parse(0x3F, &[]) == failed(b"eeprom"));
        assert!(parse(0x3F, &[1]) == failed(b"length"));
        assert!(parse(0x40, &[7; 16]) == failed(b"eeprom"));
        assert!(parse(0x40, &[7; 15]) == failed(b"length"));
        assert!(parse(0x40, &[]) == failed(b"length"));

        assert!(parse(999, &[1]) == sent(Msg::None));

        // a length that does not fit in the buffer must not panic
        let too_long = MAX_RX_DATA as u32 + 1;
        let reply = parse_tlv(59, too_long, &[0; MAX_RX_DATA], &mut sender, &info);
        assert!(reply == MgmtLinkMessage::None);
        assert!(receiver.recv() == Msg::None);

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_send_replies() {
        // make sure that sending does not panic
        send(MgmtLinkMessage::OutPong { data: Vec::new(0) });
        send(MgmtLinkMessage::OutVersion { version: 19 });
        send(MgmtLinkMessage::OutSframeKey { key: [7; 16] });
        send(MgmtLinkMessage::OutDeviceId { device_id: 7 });
        send(MgmtLinkMessage::OutExtraRandom {
            extra_random: [7; 16],
        });
        send(MgmtLinkMessage::OutAck);
        send(MgmtLinkMessage::OutError { reason: b"eeprom" });
    }
}
