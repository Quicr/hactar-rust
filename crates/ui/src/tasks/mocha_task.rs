//! The `mocha_task` module contains the implementation of the MOCHA task.
//!
//! This task sets up the MoQ channels used for
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/) and keeps
//! track of their state. It publishes the text that the user enters, and gets and prints the
//! objects that NET reports.

use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::moq::{FullTrackName, MoqChannelState, MoqGetObject, MoqPublishObject, MoqSetupChannel};
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use nstd::vec::Vec;
use nstd::{error, warn};

/// Structure representing the MOCHA task.
pub struct MochaTask {}

/// The number of channels. Channel ids are the index in the array of channels.
const NUM_CHANNELS: usize = 10;

/// The channel id of the track that this device publishes its chat messages on.
const CHAT_CHANNEL_ID: u16 = 0;

// The fields of the track namespace for a chat channel, from section 3.2 of the MOCHA
// chat draft. The client id is the last one.
// TODO get these from the configuration
const PROVIDER: &[u8] = b"quicr.org";
const ORG_ID: &[u8] = b"acme";
const TEAM_ID: &[u8] = b"engineering";
const CHANNEL_ID: &[u8] = b"general";

/// Start of the track name. The device id follows it.
const TRACK_NAME_PREFIX: &[u8; 7] = b"msg_v1_";

/// Size of a device id in hex
const HEX_ID_SIZE: usize = 8;

#[derive(Copy, Clone)]
struct Channel {
    state: MoqChannelState,
}

pub struct Data {
    channels: [Channel; NUM_CHANNELS],
}

impl Data {
    /// Creates a new `Data` instance where no channel is used.
    pub const fn new() -> Self {
        Data {
            channels: [Channel {
                state: MoqChannelState::Unused,
            }; NUM_CHANNELS],
        }
    }

    /// Sets the state of a channel. The channel id can come from the NET CPU, so one that
    /// is too big is ignored.
    fn set_state(&mut self, channel_id: u16, state: MoqChannelState) {
        match self.channels.get_mut(usize::from(channel_id)) {
            Some(channel) => channel.state = state,
            None => warn!("Mocha unknown channel {}", channel_id),
        }
    }

    /// Makes the message that publishes `text` on the chat channel, or returns `None` if the
    /// channel is not ready.
    fn publish_text<'a>(&self, text: &'a [u8]) -> Option<MoqPublishObject<'a>> {
        if self.channels[usize::from(CHAT_CHANNEL_ID)].state != MoqChannelState::Ready {
            warn!("Mocha chat channel not ready - could not publish");
            return None;
        }
        // TODO The MOCHA chat draft says that the group id is the time in minutes, and that
        // the object id counts the messages in the group.
        Some(MoqPublishObject::new(CHAT_CHANNEL_ID, 1, 1, text))
    }
}

/// Information about the MOCHA task.
const MOCHA_TASK_INFO: TaskInfo = TaskInfo {
    name: b"Mocha___",
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 500,
};

/// Asks NET to set up the chat channel, and returns the new state of the channel.
///
/// If the device id can not be read the channel is not set up, as the track name would not
/// be unique to this device.
fn start_chat_channel(info: &bsp::info::Info) -> MoqChannelState {
    match info.get_device_id() {
        Ok(device_id) => {
            setup_chat_channel(device_id, |message| message.send());
            MoqChannelState::Pending
        }
        Err(_) => {
            error!("Mocha could not read device ID from EEPROM");
            MoqChannelState::Error
        }
    }
}

/// Makes the message that sets up the chat channel and passes it to `send`.
fn setup_chat_channel(device_id: u32, send: impl FnOnce(MoqSetupChannel)) {
    // TODO The MOCHA identity draft says that both of these ids are an HMAC with a key from
    // the login. There is no login yet, so use the device id for both.
    let id = to_hex(device_id);

    let namespace = [
        b"mocha_v1",
        PROVIDER,
        ORG_ID,
        b"chat",
        TEAM_ID,
        CHANNEL_ID,
        &id,
    ];

    let mut name = [0; TRACK_NAME_PREFIX.len() + HEX_ID_SIZE];
    name[..TRACK_NAME_PREFIX.len()].copy_from_slice(TRACK_NAME_PREFIX);
    name[TRACK_NAME_PREFIX.len()..].copy_from_slice(&id);

    let track = FullTrackName::new(&namespace, &name);
    send(MoqSetupChannel::new(CHAT_CHANNEL_ID, track));
}

/// The value as 8 lower case hex digits.
fn to_hex(value: u32) -> [u8; HEX_ID_SIZE] {
    let mut hex = [0; HEX_ID_SIZE];
    for (i, digit) in hex.iter_mut().enumerate() {
        let shift = 4 * (HEX_ID_SIZE - 1 - i);
        *digit = b"0123456789abcdef"[((value >> shift) & 0xF) as usize];
    }
    hex
}

pub fn recv(
    msg: &Msg,
    sender: &mut crate::mpsc::Sender<Msg>,
    bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    match msg {
        // NET only sends this when the status changes. Set up the channel every time, as
        // NET may have restarted and forgotten it.
        Msg::MoqRelayStatus(true) => {
            let state = start_chat_channel(&bsp.info);
            task_data.mocha.set_state(CHAT_CHANNEL_ID, state);
        }
        Msg::MoqChannelStatus { channel_id, state } => {
            task_data.mocha.set_state(*channel_id, *state);
        }
        Msg::TextInput { input } => {
            match task_data.mocha.publish_text(&input.data[..input.len()]) {
                Some(message) => message.send(),
                None => warn!("Mocha chat channel is not ready, text not sent"),
            }
        }
        Msg::MoqGotObject {
            channel_id,
            group_id,
            object_id,
        } => {
            MoqGetObject::new(*channel_id, *group_id, *object_id).send();
        }
        Msg::MoqObject { payload, .. } => {
            // A payload can be longer than the text of a PrintMsg, but that is already much
            // longer than a line of the display, so only the start is needed.
            let mut text = Vec::new(0);
            let size = payload.len().min(text.capacity());
            for byte in &payload.data[..size] {
                text.push(*byte);
            }
            sender.send(Msg::PrintMsg { text });
        }
        _ => {}
    }
}

impl Task for MochaTask {
    /// Method to execute the MOCHA task.
    /// There is nothing to do yet, as this only reacts to messages.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        _task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
    }

    /// Returns the information about the MOCHA task.
    fn info(&self) -> &'static TaskInfo {
        &MOCHA_TASK_INFO
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::mpsc;

    #[test]
    fn test_to_hex() {
        assert_eq!(&to_hex(0), b"00000000");
        assert_eq!(&to_hex(42), b"0000002a");
        assert_eq!(&to_hex(0x1234ABCD), b"1234abcd");
        assert_eq!(&to_hex(u32::MAX), b"ffffffff");
    }

    #[test]
    fn test_setup_chat_channel() {
        let mut sent = false;
        setup_chat_channel(42, |message| {
            let namespace: [&[u8]; 7] = [
                b"mocha_v1",
                b"quicr.org",
                b"acme",
                b"chat",
                b"engineering",
                b"general",
                b"0000002a",
            ];
            let track = FullTrackName::new(&namespace, b"msg_v1_0000002a");
            assert_eq!(message, MoqSetupChannel::new(0, track));
            sent = true;
        });
        assert!(sent);
    }

    #[test]
    fn test_relay_status() {
        let (mut sender, _receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();

        // Returns the state of the chat channel after receiving `msg`
        let mut receive = |msg: Msg| {
            recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);
            task_data.mocha.channels[0].state
        };

        // the setup is only started when the relay is ready
        assert_eq!(receive(Msg::MoqRelayStatus(false)), MoqChannelState::Unused);
        // The simulator has no EEPROM, so it gets as far as reading the device id.
        assert_eq!(receive(Msg::MoqRelayStatus(true)), MoqChannelState::Error);

        let ready = Msg::MoqChannelStatus {
            channel_id: 0,
            state: MoqChannelState::Ready,
        };
        assert_eq!(receive(ready), MoqChannelState::Ready);

        // it is started again if the relay becomes ready again
        assert_eq!(receive(Msg::MoqRelayStatus(true)), MoqChannelState::Error);

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_publish_text() {
        let mut data = Data::new();
        for state in [
            MoqChannelState::Unused,
            MoqChannelState::Pending,
            MoqChannelState::Error,
        ] {
            data.set_state(0, state);
            assert_eq!(data.publish_text(b"Hi"), None);
        }
        // another channel being ready makes no difference
        data.set_state(1, MoqChannelState::Ready);
        assert_eq!(data.publish_text(b"Hi"), None);

        data.set_state(0, MoqChannelState::Ready);
        assert_eq!(
            data.publish_text(b"Hi"),
            Some(MoqPublishObject::new(0, 1, 1, b"Hi"))
        );
        // the longest text that can be entered
        assert!(data.publish_text(&[b'x'; 160]).is_some());
    }

    #[test]
    fn test_objects() {
        use core::ptr; // hal::read! needs this and cpu
        use hal::cpu::{self, USART2};

        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        let mut receive =
            |msg: Msg| recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);

        // The simulated UART only has the last byte sent, which is the end of the text or
        // of the object id.
        let mut input = Vec::new(0);
        input.push(b'H');
        input.push(b'i');
        hal::init(0); // the simulated registers do not work before this
        hal::uart::write2(0);
        receive(Msg::TextInput { input });
        assert_eq!(hal::read!(USART2.dr), 0);
        receive(Msg::MoqChannelStatus {
            channel_id: 0,
            state: MoqChannelState::Ready,
        });
        receive(Msg::TextInput { input });
        assert_eq!(hal::read!(USART2.dr), u32::from(b'i'));

        receive(Msg::MoqGotObject {
            channel_id: 0,
            group_id: 1,
            object_id: 0x2A,
        });
        assert_eq!(hal::read!(USART2.dr), 0x2A);
        assert!(receiver.recv() == Msg::None);

        // the payload is printed, and the longest one is cut off instead of a panic
        for (size, printed) in [(0, 0), (5, 5), (160, 160), (200, 160)] {
            let mut payload = Vec::new(0);
            for i in 0..size {
                payload.push(i as u8);
            }
            receive(Msg::MoqObject {
                channel_id: 0,
                group_id: 1,
                object_id: 1,
                payload,
            });
            let Msg::PrintMsg { text } = receiver.recv() else {
                panic!("nothing printed");
            };
            assert_eq!(text.data[..text.len()], payload.data[..printed]);
            assert!(receiver.recv() == Msg::None);
        }

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_set_state() {
        let mut data = Data::new();
        assert_eq!(data.channels.len(), 10);
        assert!(
            data.channels
                .iter()
                .all(|channel| channel.state == MoqChannelState::Unused)
        );

        data.set_state(0, MoqChannelState::Pending);
        data.set_state(9, MoqChannelState::Ready);
        assert_eq!(data.channels[0].state, MoqChannelState::Pending);
        assert_eq!(data.channels[1].state, MoqChannelState::Unused);
        assert_eq!(data.channels[9].state, MoqChannelState::Ready);

        // channel ids that are too big must not panic
        data.set_state(10, MoqChannelState::Ready);
        data.set_state(u16::MAX, MoqChannelState::Ready);
    }
}
