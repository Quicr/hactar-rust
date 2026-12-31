//! The `chat_mocha_task` module contains the implementation of the MOCHA task.
//!
//! This task sets up the MoQ channels used for
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/) and keeps
//! track of their state. It publishes the text that the user enters, and gets and prints the
//! objects that NET reports.
//!
//! Channel 0 is the roster track of this device, which tells the others about it. Channels 1 to
//! 10 are the chat tracks of the devices with id 0 to 9. This subscribes to all of those,
//! including the one of this device, but only publishes on the one of this device. A device with
//! any other device id has a roster track, but can not publish text.

use super::{Task, TaskData};
use crate::clock::Clock;
use crate::json::{RosterStatus, encode_roster, push_integer};
use crate::metrics::Metrics;
use crate::moq::{
    MAX_NAMESPACE_FIELD_SIZE, MAX_NAMESPACE_FIELDS, MAX_TRACK_NAME_SIZE, MoqChannelState,
    MoqChannelType,
};
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::timer::{self, MicroSeconds};
use nstd::vec::Vec;
use nstd::{error, warn};

/// Structure representing the MOCHA task.
pub struct ChatMochaTask {}

/// The channel for the roster track of this device.
const ROSTER_CHANNEL: u16 = 0;

/// The channel for the chat track of device 0. The ones of the other devices follow it.
const FIRST_CHAT_CHANNEL: u16 = 1;

/// The number of devices that can chat. Their ids start at 0.
const NUM_DEVICES: u16 = 10;

// Device ids are printed as one digit
const _: () = assert!(NUM_DEVICES <= 10);

/// The number of channels. The channel id is the index in the array of channels.
const NUM_CHANNELS: u16 = FIRST_CHAT_CHANNEL + NUM_DEVICES;

/// Printed in front of the text that the user enters.
const OUTBOUND_PREFIX: &[u8] = b"> ";

/// Printed in front of messages when they come from the relay, after the device id
const INBOUND_PREFIX: &[u8] = b"< ";

// The fields of the track namespaces, from sections 3.2 and 8.1 of the MOCHA chat draft. The
// client id is the last one.
// TODO get these from the configuration
const PROVIDER: &[u8] = b"quicr.org";
const ORG_ID: &[u8] = b"acme";
const TEAM_ID: &[u8] = b"engineering";
const CHANNEL_ID: &[u8] = b"general";

/// Start of the name of a chat track. The device id follows it.
const CHAT_NAME_PREFIX: &[u8] = b"msg_v1_";

/// Start of the name of a roster track. The device id follows it.
const ROSTER_NAME_PREFIX: &[u8] = b"user_";

/// Start of the display name of a device. The device id follows it.
const NAME_PREFIX: &[u8] = b"Device ";

/// The longest display name, as a device id has up to 10 digits
const MAX_NAME_SIZE: usize = NAME_PREFIX.len() + 10;

/// Size of a device id in hex
const HEX_ID_SIZE: usize = 8;

#[derive(Copy, Clone)]
struct Channel {
    state: MoqChannelState,
}

pub struct Data {
    channels: [Channel; NUM_CHANNELS as usize],
    /// The id of this device, from when the relay last became ready.
    device_id: u32,
    /// The next channel to set up, or `NUM_CHANNELS` if there are none left to set up.
    next_setup: u16,
    clock: Clock,
    /// The group of the last object published.
    group_id: u64,
    /// The id for the next object in that group.
    next_object_id: u64,
    /// Whether the roster still has to be published on this connection to the relay.
    roster_due: bool,
    /// When this device first published the roster, in ms since 1970.
    joined_at_ms: Option<u64>,
}

impl Data {
    /// Creates a new `Data` instance where no channel is used.
    pub const fn new() -> Self {
        Data {
            channels: [Channel {
                state: MoqChannelState::Unused,
            }; NUM_CHANNELS as usize],
            device_id: 0,
            next_setup: NUM_CHANNELS,
            clock: Clock::new(),
            group_id: 0,
            next_object_id: 0,
            roster_due: false,
            joined_at_ms: None,
        }
    }

    /// Sets the state of a channel. The channel id can come from the NET CPU, so one that
    /// is too big is ignored.
    fn set_state(&mut self, channel_id: u16, state: MoqChannelState) {
        match self.channels.get_mut(usize::from(channel_id)) {
            Some(channel) => channel.state = state,
            None => warn!("ChatMocha unknown channel {}", channel_id),
        }
    }

    /// Starts setting up all the channels, which the task then does one at a time.
    fn start_setup(&mut self, device_id: u32) {
        self.device_id = device_id;
        // NET may have restarted and forgotten the channels
        for channel in &mut self.channels {
            channel.state = MoqChannelState::Unused;
        }
        self.next_setup = 0;
        self.roster_due = true;
    }

    /// Stops setting up channels, for when the relay is not ready.
    fn stop_setup(&mut self) {
        self.next_setup = NUM_CHANNELS;
        self.roster_due = false;
    }

    /// Sets up a channel for the roster track of this device, and returns the message for that.
    fn setup_roster_channel(&mut self, channel_id: u16) -> Msg {
        self.set_state(channel_id, MoqChannelState::Pending);
        setup_track(
            channel_id,
            MoqChannelType::Publish,
            b"roster",
            ROSTER_NAME_PREFIX,
            self.device_id,
        )
    }

    /// Sets up a channel for the chat track of the device with id `dev_id`, and returns the
    /// message for that. It publishes if that is this device, and otherwise subscribes.
    fn setup_chat_channel(&mut self, channel_id: u16, dev_id: u32) -> Msg {
        self.set_state(channel_id, MoqChannelState::Pending);
        let channel_type = if dev_id == self.device_id {
            MoqChannelType::Publish
        } else {
            MoqChannelType::Subscribe
        };
        setup_track(channel_id, channel_type, b"chat", CHAT_NAME_PREFIX, dev_id)
    }

    /// Makes the message that publishes the roster. This returns `None` if that was already done on this connection to the relay, or if it has to wait for the channels to be
    /// set up or for the time.
    ///
    /// The MOCHA chat draft does not say what the ids of a roster object are. Each one replaces
    /// the one before it, so each one is in a new group, and the group id is the time in ms.
    fn publish_roster(&mut self) -> Option<Msg> {
        if !self.roster_due || self.next_setup < NUM_CHANNELS {
            return None;
        }
        let now_ms = self.clock.unix_ms()?;
        self.roster_due = false;
        let joined_at_ms = *self.joined_at_ms.get_or_insert(now_ms);

        // TODO get the user id and the display name from the configuration
        let id = self.device_id;
        let mut name = to_vec::<MAX_NAME_SIZE>(NAME_PREFIX);
        push_integer(&mut name, u64::from(id)); // this always fits
        let name = core::str::from_utf8(&name.data[..name.len()]).unwrap_or("Device");
        let Some(payload) = encode_roster(id, name, id, joined_at_ms, RosterStatus::Active) else {
            error!("ChatMocha roster is too long, not sent");
            return None;
        };
        Some(Msg::MoqPublishObject {
            channel_id: ROSTER_CHANNEL,
            group_id: now_ms,
            object_id: 0,
            payload,
        })
    }

    /// Makes the message that publishes `text` on the channel of this device, or returns `None`
    /// if it can not be sent now.
    ///
    /// The channel only has to be set up, not ready. The state is about the subscription, and a
    /// relay can reject that until something has been published. NET keeps objects that it can
    /// not publish yet.
    ///
    /// As in sections 3.4 and 3.5 of the MOCHA chat draft, the group id is the NTP time in
    /// minutes, and the object ids in each group count up from 0.
    ///
    /// TODO If the UI restarts and publishes again in the same minute, it uses the same ids again.
    fn publish_text(&mut self, text: &[u8], now: MicroSeconds) -> Option<Msg> {
        // There is no channel if the device id is too big
        let channel_id = self.device_id.saturating_add(u32::from(FIRST_CHAT_CHANNEL));
        let state = match self.channels.get(channel_id as usize) {
            Some(channel) => channel.state,
            None => MoqChannelState::Unused,
        };
        if state == MoqChannelState::Unused {
            warn!(
                "ChatMocha channel {} is not set up, text not sent",
                channel_id
            );
            return None;
        }
        let channel_id = channel_id as u16; // it is less than `NUM_CHANNELS`

        self.clock.update(now);
        let Some(minutes) = self.clock.ntp_minutes() else {
            warn!("ChatMocha has no time from NET, text not sent");
            return None;
        };
        // NET can correct the time to just before the start of this group. Stay in the group
        // then, as going back to the one before it would use the same object ids again.
        if minutes != self.group_id && minutes + 1 != self.group_id {
            self.group_id = minutes;
            self.next_object_id = 0;
        }
        let object_id = self.next_object_id;
        self.next_object_id += 1;

        Some(Msg::MoqPublishObject {
            channel_id,
            group_id: self.group_id,
            object_id,
            payload: to_vec(text),
        })
    }
}

/// Information about the MOCHA task.
const CHAT_MOCHA_TASK_INFO: TaskInfo = TaskInfo {
    name: b"ChatMoch",
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 500,
};

/// The id of the device that a chat channel is for, or `None` if this is not a chat channel.
/// The channel id can come from the NET CPU.
fn device_of_channel(channel_id: u16) -> Option<u16> {
    let device_id = channel_id
        .checked_sub(FIRST_CHAT_CHANNEL)
        .filter(|device_id| *device_id < NUM_DEVICES);
    // NET sends the roster of this device back, and there is no use for that
    if device_id.is_none() && channel_id != ROSTER_CHANNEL {
        warn!("ChatMocha unknown channel {}", channel_id);
    }
    device_id
}

/// Makes the message that sets up a channel for a track of a device.
fn setup_track(
    channel_id: u16,
    channel_type: MoqChannelType,
    service: &[u8],
    name_prefix: &[u8],
    dev_id: u32,
) -> Msg {
    // TODO The MOCHA identity draft says that both of these ids are an HMAC with a key from
    // the login. There is no login yet, so use the device id for both.
    let id = to_hex(dev_id);

    let fields: [&[u8]; MAX_NAMESPACE_FIELDS] = [
        b"mocha_v1",
        PROVIDER,
        ORG_ID,
        service,
        TEAM_ID,
        CHANNEL_ID,
        &id,
    ];

    let mut track_name = to_vec::<MAX_TRACK_NAME_SIZE>(name_prefix);
    for byte in id {
        track_name.push(byte);
    }

    Msg::MoqSetupChannel {
        channel_id,
        channel_type,
        namespace: fields.map(to_vec::<MAX_NAMESPACE_FIELD_SIZE>),
        track_name,
    }
}

/// Copies the bytes. Panics if they do not fit.
fn to_vec<const N: usize>(bytes: &[u8]) -> Vec<u8, N> {
    let mut out = Vec::new(0);
    for byte in bytes {
        out.push(*byte);
    }
    out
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

/// Makes the message that prints `text` with `prefix` in front of it.
///
/// This can be longer than the text of a `PrintMsg`, but that is already much longer than a
/// line of the display, so only the start is printed then.
fn print_msg(prefix: &[u8], text: &[u8]) -> Msg {
    let mut line = Vec::new(0);
    let capacity = line.capacity();
    for byte in prefix.iter().chain(text).take(capacity) {
        line.push(*byte);
    }
    Msg::PrintMsg { text: line }
}

pub fn recv(
    msg: &Msg,
    sender: &mut crate::mpsc::Sender<Msg>,
    bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    match msg {
        // NET only sends this when the status changes. Set up the channels every time, as
        // NET may have restarted and forgotten them.
        Msg::MoqRelayStatus(true) => {
            task_data.chat_mocha.start_setup(bsp.info.get_device_id());
        }
        Msg::MoqRelayStatus(false) => task_data.chat_mocha.stop_setup(),
        Msg::MoqChannelStatus { channel_id, state } => {
            task_data.chat_mocha.set_state(*channel_id, *state);
        }
        Msg::CurrentTime { unix_ms } => {
            task_data
                .chat_mocha
                .clock
                .set(*unix_ms, timer::current_time());
        }
        Msg::TextInput { input } => {
            let text = &input.data[..input.len()];
            // show the user their own text, even if it can not be sent
            sender.send(print_msg(OUTBOUND_PREFIX, text));

            if let Some(message) = task_data
                .chat_mocha
                .publish_text(text, timer::current_time())
            {
                sender.send(message);
            }
        }
        Msg::MoqGotObject {
            channel_id,
            group_id,
            object_id,
        } if device_of_channel(*channel_id).is_some() => {
            sender.send(Msg::MoqGetObject {
                channel_id: *channel_id,
                group_id: *group_id,
                object_id: *object_id,
            });
        }
        Msg::MoqObject {
            channel_id,
            payload,
            ..
        } => {
            let Some(device_id) = device_of_channel(*channel_id) else {
                return;
            };
            let mut prefix = [0; 1 + INBOUND_PREFIX.len()];
            prefix[0] = b'0' + device_id as u8;
            prefix[1..].copy_from_slice(INBOUND_PREFIX);
            sender.send(print_msg(&prefix, &payload.data[..payload.len()]));
        }
        _ => {}
    }
}

impl Task for ChatMochaTask {
    /// Method to execute the MOCHA task.
    /// Keeps the clock running, and sets up the next channel, or publishes the roster if there
    /// is no channel left. This only sends one message each time, as all of them do not fit in
    /// the UART transmit ring buffer, and waiting for space can take so long that bytes from NET
    /// are lost.
    ///
    /// Everything else is done when a message is received.
    fn run(
        &self,
        sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        let data = &mut task_data.chat_mocha;
        data.clock.update(timer::current_time());

        let channel_id = data.next_setup;
        if channel_id >= NUM_CHANNELS {
            if let Some(message) = data.publish_roster() {
                sender.send(message);
            }
            return;
        }
        data.next_setup += 1;
        let message = if channel_id == ROSTER_CHANNEL {
            data.setup_roster_channel(channel_id)
        } else {
            let dev_id = u32::from(channel_id - FIRST_CHAT_CHANNEL);
            data.setup_chat_channel(channel_id, dev_id)
        };
        sender.send(message);
    }

    /// Returns the information about the MOCHA task.
    fn info(&self) -> &'static TaskInfo {
        &CHAT_MOCHA_TASK_INFO
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::channel::mpsc;

    #[test]
    fn test_to_hex() {
        assert_eq!(&to_hex(0), b"00000000");
        assert_eq!(&to_hex(42), b"0000002a");
        assert_eq!(&to_hex(0x1234ABCD), b"1234abcd");
        assert_eq!(&to_hex(u32::MAX), b"ffffffff");
    }

    fn channel_type(message: &Msg) -> Option<MoqChannelType> {
        match message {
            Msg::MoqSetupChannel { channel_type, .. } => Some(*channel_type),
            _ => None,
        }
    }

    /// Checks a message that sets up a channel for a track
    fn check_setup(message: Msg, expected_id: u16, service: &str, id: &str, name: &str) {
        let Msg::MoqSetupChannel {
            channel_id,
            namespace,
            track_name,
            ..
        } = message
        else {
            panic!("not a setup");
        };
        let expected: [&[u8]; 7] = [
            b"mocha_v1",
            b"quicr.org",
            b"acme",
            service.as_bytes(),
            b"engineering",
            b"general",
            id.as_bytes(),
        ];
        assert_eq!(channel_id, expected_id);
        for (field, expected) in namespace.iter().zip(expected) {
            assert_eq!(field.data[..field.len()], *expected);
        }
        assert_eq!(track_name.data[..track_name.len()], *name.as_bytes());
    }

    fn publish(channel_id: u16, group_id: u64, object_id: u64, payload: &[u8]) -> Msg {
        Msg::MoqPublishObject {
            channel_id,
            group_id,
            object_id,
            payload: to_vec(payload),
        }
    }

    #[test]
    fn test_setup_roster_channel() {
        let mut data = Data::new();
        data.device_id = 7;
        let message = data.setup_roster_channel(4);
        assert_eq!(channel_type(&message), Some(MoqChannelType::Publish));
        check_setup(message, 4, "roster", "00000007", "user_00000007");
        assert_eq!(data.channels[4].state, MoqChannelState::Pending);
    }

    #[test]
    fn test_setup_chat_channel() {
        let mut data = Data::new(); // this does not need the id of this device
        let message = data.setup_chat_channel(4, 9);
        assert_eq!(channel_type(&message), Some(MoqChannelType::Subscribe));
        check_setup(message, 4, "chat", "00000009", "msg_v1_00000009");
        assert_eq!(data.channels[4].state, MoqChannelState::Pending);
    }

    #[test]
    fn test_setup_own_chat_channel() {
        let mut data = Data::new();
        data.device_id = 9;
        let message = data.setup_chat_channel(4, 9);
        assert_eq!(channel_type(&message), Some(MoqChannelType::Publish));
    }

    #[test]
    fn test_setup_order() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();

        // Runs the task once, and checks that it set up this channel for the device with this
        // digit as the id, or that it sent nothing.
        let mut check_next = |task_data: &mut TaskData, expected: Option<(usize, u8)>| {
            let before = task_data.chat_mocha.channels;
            ChatMochaTask {}.run(&mut sender, &mut bsp, task_data, &mut metrics);
            let sent = match receiver.recv() {
                Msg::MoqSetupChannel {
                    channel_id,
                    track_name,
                    ..
                } => Some((usize::from(channel_id), track_name[track_name.len() - 1])),
                _ => None,
            };
            assert_eq!(sent, expected);
            assert!(receiver.recv() == Msg::None);
            let channel_id = expected.map(|(channel_id, _)| channel_id);
            for (i, channel) in task_data.chat_mocha.channels.iter().enumerate() {
                if Some(i) == channel_id {
                    assert_eq!(before[i].state, MoqChannelState::Unused);
                    assert_eq!(channel.state, MoqChannelState::Pending);
                } else {
                    assert_eq!(channel.state, before[i].state);
                }
            }
        };

        check_next(&mut task_data, None); // the relay is not ready

        // the roster is first
        task_data.chat_mocha.start_setup(7);
        check_next(&mut task_data, Some((0, b'7')));
        for dev_id in 0..10 {
            check_next(&mut task_data, Some((dev_id + 1, b'0' + dev_id as u8)));
        }
        check_next(&mut task_data, None); // there is no time yet, so no roster
        // a channel that failed is not set up again
        task_data.chat_mocha.set_state(3, MoqChannelState::Error);
        check_next(&mut task_data, None);

        // the relay stops being ready part way through, and then it starts from the beginning
        task_data.chat_mocha.start_setup(7);
        check_next(&mut task_data, Some((0, b'7')));
        check_next(&mut task_data, Some((1, b'0')));
        task_data.chat_mocha.stop_setup();
        check_next(&mut task_data, None);
        task_data.chat_mocha.start_setup(7);
        check_next(&mut task_data, Some((0, b'7')));

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_relay_status() {
        let (mut sender, _receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();

        // Returns the states of the first two channels after receiving `msg` and running once
        let mut receive = |msg: Msg| {
            recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);
            ChatMochaTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
            let channels = &task_data.chat_mocha.channels;
            (channels[0].state, channels[1].state)
        };
        use MoqChannelState::{Pending, Ready, Unused};

        // the setup is only started when the relay is ready
        assert_eq!(receive(Msg::MoqRelayStatus(false)), (Unused, Unused));
        // only one channel is set up each time that the task runs
        assert_eq!(receive(Msg::MoqRelayStatus(true)), (Pending, Unused));
        let ready = Msg::MoqChannelStatus {
            channel_id: 0,
            state: Ready,
        };
        assert_eq!(receive(ready), (Ready, Pending));

        // it is started again if the relay becomes ready again
        assert_eq!(receive(Msg::MoqRelayStatus(false)), (Ready, Pending));
        assert_eq!(receive(Msg::MoqRelayStatus(true)), (Pending, Unused));
        assert_eq!(task_data.chat_mocha.device_id, 0); // the simulator has no EEPROM

        mpsc::init(); // clean up after test
    }

    /// 2024-05-15 16:00 UTC, which is the start of minute 65412960 since 1900
    const START_MS: u64 = 1_715_788_800_000;
    const START_MINUTES: u64 = 65_412_960;

    #[test]
    fn test_publish_text() {
        let now = MicroSeconds(0);
        let mut data = Data::new();
        data.clock.set(START_MS, now);

        // other channels being ready makes no difference
        for channel_id in 0..10 {
            data.set_state(channel_id, MoqChannelState::Ready);
        }
        data.device_id = 9;
        assert!(data.publish_text(b"Hi", now).is_none());

        // The channel only has to be set up. Text that was not sent did not use up an object id.
        for (object_id, state) in [
            MoqChannelState::Pending,
            MoqChannelState::Ready,
            MoqChannelState::Error,
        ]
        .into_iter()
        .enumerate()
        {
            data.set_state(10, state);
            let expected = publish(10, START_MINUTES, object_id as u64, b"Hi");
            assert!(data.publish_text(b"Hi", now) == Some(expected));
        }
        // the longest text that can be entered
        assert!(data.publish_text(&[b'x'; 160], now).is_some());

        // There is no channel for a device id that is too big. The low 16 bits of 0x10001 are 1.
        for device_id in [10, 0x10001, u32::MAX] {
            data.device_id = device_id;
            assert!(data.publish_text(b"Hi", now).is_none());
        }
    }

    #[test]
    fn test_publish_roster() {
        /// Checks that the roster is published now with this group id and time of joining, or
        /// that it is not published
        fn check(data: &mut Data, expected: Option<(u64, u64)>) {
            let expected = expected.map(|(group_id, joined_at)| {
                let json = std::format!(
                    r#"{{"user_id":3,"display_name":"Device 3","dev_id":3,"joined_at":{joined_at},"status":"active"}}"#
                );
                publish(0, group_id, 0, json.as_bytes())
            });
            assert!(data.publish_roster() == expected);
        }
        let now = MicroSeconds(0);
        let mut data = Data::new();
        check(&mut data, None); // the relay is not ready

        // it waits for the channels to be set up and for the time, and is only sent once
        data.start_setup(3);
        check(&mut data, None);
        data.next_setup = NUM_CHANNELS; // all of them are set up
        check(&mut data, None);
        data.clock.set(START_MS, now);
        check(&mut data, Some((START_MS, START_MS)));
        check(&mut data, None);

        // it is sent again when the relay is back, with the same time of joining
        data.stop_setup();
        data.clock.set(START_MS + 5000, now);
        check(&mut data, None);
        data.start_setup(3);
        check(&mut data, None);
        data.next_setup = NUM_CHANNELS; // all of them are set up
        check(&mut data, Some((START_MS + 5000, START_MS)));

        // it is not sent if the relay goes away first
        data.start_setup(3);
        data.stop_setup();
        check(&mut data, None);

        // the largest device id
        data.start_setup(u32::MAX);
        data.next_setup = NUM_CHANNELS; // all of them are set up
        let json = std::format!(
            r#"{{"user_id":4294967295,"display_name":"Device 4294967295","dev_id":4294967295,"joined_at":{START_MS},"status":"active"}}"#
        );
        let expected = publish(0, START_MS + 5000, 0, json.as_bytes());
        assert!(data.publish_roster() == Some(expected));
    }

    #[test]
    fn test_ids() {
        const SECOND: u64 = 1_000_000;
        const HOUR: u64 = 3600 * SECOND;
        // the timer is not at 0 when the time arrives
        const TIMER_START: u64 = 3000 * SECOND;
        let mut data = Data::new();
        data.device_id = 0;
        data.set_state(1, MoqChannelState::Ready);
        data.clock.update(MicroSeconds(TIMER_START));
        data.clock.set(START_MS, MicroSeconds(TIMER_START));

        // (time in seconds, minutes after the start, object id)
        let mut updated = 0;
        for (seconds, minutes, object_id) in [
            (5, 0, 0),
            (6, 0, 1),
            (59, 0, 2),
            (60, 1, 0), // the first object of the next minute
            (119, 1, 1),
            (300, 5, 0), // nothing was published in some minutes
            (599, 9, 0),
            (600, 10, 0), // the hardware timer wrapped around
            (601, 10, 1),
            (3 * 3600 + 61, 181, 0),
        ] {
            // the task runs often enough to see every time that the hardware timer wraps around
            while updated + 1000 < seconds {
                updated += 1000;
                data.clock
                    .update(MicroSeconds((TIMER_START + updated * SECOND) % HOUR));
            }
            updated = seconds;
            let now = MicroSeconds((TIMER_START + seconds * SECOND) % HOUR);
            let expected = publish(1, START_MINUTES + minutes, object_id, b"Hi");
            assert!(
                data.publish_text(b"Hi", now) == Some(expected),
                "at {seconds} seconds"
            );
        }
    }

    #[test]
    fn test_time_changes() {
        let now = MicroSeconds(0);
        let mut data = Data::new();
        data.device_id = 0;
        data.set_state(1, MoqChannelState::Ready);

        // there is no time yet, and one that is too big does not count
        assert!(data.publish_text(b"Hi", now).is_none());
        data.clock.set(u64::MAX, now);
        assert!(data.publish_text(b"Hi", now).is_none());

        // (new time in ms after the start, minutes after the start, object id)
        for (ms, minutes, object_id) in [
            (59_999, 0, 0),
            (60_000, 1, 0),
            (59_998, 1, 1), // back to the minute before, but the ids of that one were used
            (60_001, 1, 2),
            (3_600_000, 60, 0),
            (600_000, 10, 0), // a large correction is followed, even if it is backwards
        ] {
            data.clock.set(START_MS + ms, now);
            let expected = publish(1, START_MINUTES + minutes, object_id, b"Hi");
            assert!(
                data.publish_text(b"Hi", now) == Some(expected),
                "at {ms} ms"
            );
        }
    }

    #[test]
    fn test_objects() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        task_data.chat_mocha.device_id = 0;
        let mut receive =
            |msg: Msg| recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);

        let input = to_vec(b"Hi");
        receive(Msg::TextInput { input });
        assert!(receiver.recv() == print_msg(b"", b"> Hi")); // printed but not sent
        assert!(receiver.recv() == Msg::None);
        receive(Msg::MoqChannelStatus {
            channel_id: 1,
            state: MoqChannelState::Ready,
        });
        receive(Msg::TextInput { input });
        assert!(receiver.recv() == print_msg(b"", b"> Hi")); // not sent without the time
        assert!(receiver.recv() == Msg::None);
        receive(Msg::CurrentTime { unix_ms: START_MS });
        receive(Msg::TextInput { input });
        assert!(receiver.recv() == print_msg(b"", b"> Hi"));
        assert!(receiver.recv() == publish(1, START_MINUTES, 0, b"Hi"));
        assert!(receiver.recv() == Msg::None);

        // the longest text that can be entered is all sent, but the end is not printed
        let mut longest = Vec::new(0);
        while longest.len() < longest.capacity() {
            longest.push(b'x');
        }
        longest.data[longest.len() - 1] = b'y';
        receive(Msg::TextInput { input: longest });
        let Msg::PrintMsg { text } = receiver.recv() else {
            panic!("nothing printed");
        };
        assert_eq!(text.len(), 160);
        assert_eq!(text.data[..2], *b"> ");
        assert_eq!(text.data[2..], [b'x'; 158]);
        assert!(receiver.recv() == publish(1, START_MINUTES, 1, &longest.data));
        assert!(receiver.recv() == Msg::None);

        receive(Msg::MoqGotObject {
            channel_id: 1,
            group_id: 1,
            object_id: 0x2A,
        });
        let get = Msg::MoqGetObject {
            channel_id: 1,
            group_id: 1,
            object_id: 0x2A,
        };
        assert!(receiver.recv() == get);
        assert!(receiver.recv() == Msg::None);

        // the payload is printed after the device id, and the longest one is cut off instead of
        // a panic
        for (channel_id, size, printed) in [
            (1, 0, 0),
            (1, 5, 5),
            (1, 157, 157),
            (1, 160, 157),
            (1, 200, 157),
            (2, 5, 5),
            (10, 5, 5),
        ] {
            let mut payload = Vec::new(0);
            for i in 0..size {
                payload.push(i as u8);
            }
            receive(Msg::MoqObject {
                channel_id,
                group_id: 1,
                object_id: 1,
                payload,
            });
            let Msg::PrintMsg { text } = receiver.recv() else {
                panic!("nothing printed");
            };
            assert_eq!(text.data[..3], [b'0' + channel_id as u8 - 1, b'<', b' ']);
            assert_eq!(text.data[3..text.len()], payload.data[..printed]);
            assert!(receiver.recv() == Msg::None);
        }

        // the roster of this device, and objects for channels that do not exist, are ignored
        for channel_id in [0, 11, u16::MAX] {
            receive(Msg::MoqGotObject {
                channel_id,
                group_id: 1,
                object_id: 0x2B,
            });
            assert!(receiver.recv() == Msg::None);
            receive(Msg::MoqObject {
                channel_id,
                group_id: 1,
                object_id: 1,
                payload: Vec::new(0),
            });
            assert!(receiver.recv() == Msg::None);
        }

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_set_state() {
        let mut data = Data::new();
        assert_eq!(data.channels.len(), 11);
        assert!(
            data.channels
                .iter()
                .all(|channel| channel.state == MoqChannelState::Unused)
        );

        data.set_state(0, MoqChannelState::Pending);
        data.set_state(10, MoqChannelState::Ready);
        assert_eq!(data.channels[0].state, MoqChannelState::Pending);
        assert_eq!(data.channels[1].state, MoqChannelState::Unused);
        assert_eq!(data.channels[10].state, MoqChannelState::Ready);

        // channel ids that are too big must not panic
        data.set_state(11, MoqChannelState::Ready);
        data.set_state(u16::MAX, MoqChannelState::Ready);
    }
}
