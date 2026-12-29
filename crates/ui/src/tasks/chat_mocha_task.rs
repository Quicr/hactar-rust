//! The `chat_mocha_task` module contains the implementation of the MOCHA task.
//!
//! This task sets up the MoQ channels used for
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/) and keeps
//! track of their state. It publishes the text that the user enters, and gets and prints the
//! objects that NET reports.
//!
//! There is a channel for each device id from 0 to 9, and the channel id is the same as the
//! device id. This subscribes to all of them, including the one of this device, but only
//! publishes on the one of this device. A device with any other device id can not publish.

use super::{Task, TaskData};
use crate::clock::Clock;
use crate::metrics::Metrics;
use crate::moq::{FullTrackName, MoqChannelState, MoqGetObject, MoqPublishObject, MoqSetupChannel};
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::i2c;
use hal::timer::{self, MicroSeconds};
use nstd::vec::Vec;
use nstd::{error, warn};

/// Structure representing the MOCHA task.
pub struct ChatMochaTask {}

/// The number of channels. There is one for each device, and the channel id is the device id.
/// It is also the index in the array of channels.
const NUM_CHANNELS: usize = 10;

// Channel ids are printed as one digit
const _: () = assert!(NUM_CHANNELS <= 10);

/// Printed in front of the text that the user enters.
const OUTBOUND_PREFIX: &[u8] = b"> ";

/// Printed in front of messages when they come from the relay, after the device id
const INBOUND_PREFIX: &[u8] = b"< ";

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
    /// The channel of this device, or `None` if it can not publish.
    publish_channel: Option<u16>,
    /// The next channel to set up, or `NUM_CHANNELS` if there are none left to set up.
    next_setup: usize,
    clock: Clock,
    /// The group of the last object published.
    group_id: u64,
    /// The id for the next object in that group.
    next_object_id: u64,
}

impl Data {
    /// Creates a new `Data` instance where no channel is used.
    pub const fn new() -> Self {
        Data {
            channels: [Channel {
                state: MoqChannelState::Unused,
            }; NUM_CHANNELS],
            publish_channel: None,
            next_setup: NUM_CHANNELS,
            clock: Clock::new(),
            group_id: 0,
            next_object_id: 0,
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

    /// Starts setting up all the channels, which `setup_next_channel` then does one at a time.
    fn start_setup(&mut self, publish_channel: Option<u16>) {
        self.publish_channel = publish_channel;
        // NET may have restarted and forgotten the channels
        for channel in &mut self.channels {
            channel.state = MoqChannelState::Unused;
        }
        self.next_setup = 0;
    }

    /// Stops setting up channels, for when the relay is not ready.
    fn stop_setup(&mut self) {
        self.next_setup = NUM_CHANNELS;
    }

    /// Passes the message that sets up the next channel to `send`, if there is one left.
    fn setup_next_channel(&mut self, send: impl FnOnce(MoqSetupChannel)) {
        if self.next_setup >= NUM_CHANNELS {
            return;
        }
        let channel_id = self.next_setup as u16;
        setup_channel(channel_id, send);
        self.set_state(channel_id, MoqChannelState::Pending);
        self.next_setup += 1;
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
    fn publish_text<'a>(
        &mut self,
        text: &'a [u8],
        now: MicroSeconds,
    ) -> Option<MoqPublishObject<'a>> {
        let Some(channel_id) = self.publish_channel else {
            warn!("ChatMocha has no channel to publish on, text not sent");
            return None;
        };
        if self.channels[usize::from(channel_id)].state == MoqChannelState::Unused {
            warn!("ChatMocha channel is not set up, text not sent");
            return None;
        }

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

        Some(MoqPublishObject::new(
            channel_id,
            self.group_id,
            object_id,
            text,
        ))
    }
}

/// Information about the MOCHA task.
const CHAT_MOCHA_TASK_INFO: TaskInfo = TaskInfo {
    name: b"ChatMoch",
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 500,
};

/// The channel that the device with this id publishes on, or `None` if it has no channel.
fn channel_of_device(device_id: Result<u32, i2c::Error>) -> Option<u16> {
    match device_id {
        Ok(device_id) if device_id < NUM_CHANNELS as u32 => Some(device_id as u16),
        Ok(device_id) => {
            error!(
                "ChatMocha device ID {} is too big, can not publish",
                device_id
            );
            None
        }
        Err(_) => {
            error!("ChatMocha could not read device ID from EEPROM, can not publish");
            None
        }
    }
}

/// Whether there is a channel with this id. The channel id can come from the NET CPU.
fn is_channel(channel_id: u16) -> bool {
    let known = usize::from(channel_id) < NUM_CHANNELS;
    if !known {
        warn!("ChatMocha object for unknown channel {}", channel_id);
    }
    known
}

/// Makes the message that sets up the channel of a device and passes it to `send`.
fn setup_channel(channel_id: u16, send: impl FnOnce(MoqSetupChannel)) {
    // TODO The MOCHA identity draft says that both of these ids are an HMAC with a key from
    // the login. There is no login yet, so use the device id for both.
    let id = to_hex(u32::from(channel_id));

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
    send(MoqSetupChannel::new(channel_id, track));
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
            let publish_channel = channel_of_device(bsp.info.get_device_id());
            task_data.chat_mocha.start_setup(publish_channel);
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
                message.send();
            }
        }
        Msg::MoqGotObject {
            channel_id,
            group_id,
            object_id,
        } if is_channel(*channel_id) => {
            MoqGetObject::new(*channel_id, *group_id, *object_id).send();
        }
        Msg::MoqObject {
            channel_id,
            payload,
            ..
        } if is_channel(*channel_id) => {
            let mut prefix = [0; 1 + INBOUND_PREFIX.len()];
            prefix[0] = b'0' + *channel_id as u8;
            prefix[1..].copy_from_slice(INBOUND_PREFIX);
            sender.send(print_msg(&prefix, &payload.data[..payload.len()]));
        }
        _ => {}
    }
}

impl Task for ChatMochaTask {
    /// Method to execute the MOCHA task.
    /// Keeps the clock running, and sets up the next channel if there is one left. This only
    /// does one each time, as all of them do not fit in the UART transmit ring buffer, and
    /// waiting for space can take so long that bytes from NET are lost.
    ///
    /// Everything else is done when a message is received.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        task_data.chat_mocha.clock.update(timer::current_time());
        task_data
            .chat_mocha
            .setup_next_channel(|message| message.send());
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

    #[test]
    fn test_setup_channels() {
        /// Checks that the next channel to be set up is this one, or that there is none
        fn check_next(data: &mut Data, expected: Option<u16>) {
            let mut sent = false;
            data.setup_next_channel(|message| {
                let channel_id = expected.expect("a channel was set up");
                let id = std::format!("0000000{channel_id}");
                let name = std::format!("msg_v1_{id}");
                let namespace: [&[u8]; 7] = [
                    b"mocha_v1",
                    b"quicr.org",
                    b"acme",
                    b"chat",
                    b"engineering",
                    b"general",
                    id.as_bytes(),
                ];
                let track = FullTrackName::new(&namespace, name.as_bytes());
                assert_eq!(message, MoqSetupChannel::new(channel_id, track));
                sent = true;
            });
            assert_eq!(sent, expected.is_some());
        }

        let mut data = Data::new();
        check_next(&mut data, None); // the relay is not ready

        data.start_setup(None); // it can still subscribe if it can not publish
        for channel_id in 0..10 {
            let index = usize::from(channel_id);
            assert_eq!(data.channels[index].state, MoqChannelState::Unused);
            check_next(&mut data, Some(channel_id));
            assert_eq!(data.channels[index].state, MoqChannelState::Pending);
        }
        check_next(&mut data, None);
        // a channel that failed is not set up again
        data.set_state(3, MoqChannelState::Error);
        check_next(&mut data, None);

        // the relay stops being ready part way through, and then it starts from the beginning
        data.start_setup(None);
        assert_eq!(data.channels[3].state, MoqChannelState::Unused);
        check_next(&mut data, Some(0));
        check_next(&mut data, Some(1));
        data.stop_setup();
        check_next(&mut data, None);
        data.start_setup(None);
        check_next(&mut data, Some(0));
    }

    #[test]
    fn test_channel_of_device() {
        assert_eq!(channel_of_device(Ok(0)), Some(0));
        assert_eq!(channel_of_device(Ok(9)), Some(9));
        assert_eq!(channel_of_device(Ok(10)), None);
        // the low 16 bits of this are 1
        assert_eq!(channel_of_device(Ok(0x10001)), None);
        assert_eq!(channel_of_device(Err(i2c::Error::Nack)), None);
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
        // The simulator has no EEPROM, but it subscribes without a device id. Only one channel
        // is set up each time that the task runs.
        assert_eq!(receive(Msg::MoqRelayStatus(true)), (Pending, Unused));
        let ready = Msg::MoqChannelStatus {
            channel_id: 0,
            state: Ready,
        };
        assert_eq!(receive(ready), (Ready, Pending));

        // it is started again if the relay becomes ready again
        assert_eq!(receive(Msg::MoqRelayStatus(false)), (Ready, Pending));
        assert_eq!(receive(Msg::MoqRelayStatus(true)), (Pending, Unused));
        assert_eq!(task_data.chat_mocha.publish_channel, None);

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
        // without a device id there is no channel to publish on
        data.set_state(0, MoqChannelState::Ready);
        assert_eq!(data.publish_text(b"Hi", now), None);

        // another channel being ready makes no difference
        data.publish_channel = Some(9);
        assert_eq!(data.publish_text(b"Hi", now), None);

        // The channel only has to be set up. Text that was not sent did not use up an object id.
        for (object_id, state) in [
            MoqChannelState::Pending,
            MoqChannelState::Ready,
            MoqChannelState::Error,
        ]
        .into_iter()
        .enumerate()
        {
            data.set_state(9, state);
            assert_eq!(
                data.publish_text(b"Hi", now),
                Some(MoqPublishObject::new(
                    9,
                    START_MINUTES,
                    object_id as u64,
                    b"Hi"
                ))
            );
        }
        // the longest text that can be entered
        assert!(data.publish_text(&[b'x'; 160], now).is_some());
    }

    #[test]
    fn test_ids() {
        const SECOND: u64 = 1_000_000;
        const HOUR: u64 = 3600 * SECOND;
        // the timer is not at 0 when the time arrives
        const TIMER_START: u64 = 3000 * SECOND;
        let mut data = Data::new();
        data.publish_channel = Some(0);
        data.set_state(0, MoqChannelState::Ready);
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
            assert_eq!(
                data.publish_text(b"Hi", now),
                Some(MoqPublishObject::new(
                    0,
                    START_MINUTES + minutes,
                    object_id,
                    b"Hi"
                )),
                "at {seconds} seconds"
            );
        }
    }

    #[test]
    fn test_time_changes() {
        let now = MicroSeconds(0);
        let mut data = Data::new();
        data.publish_channel = Some(0);
        data.set_state(0, MoqChannelState::Ready);

        // there is no time yet, and one that is too big does not count
        assert_eq!(data.publish_text(b"Hi", now), None);
        data.clock.set(u64::MAX, now);
        assert_eq!(data.publish_text(b"Hi", now), None);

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
            assert_eq!(
                data.publish_text(b"Hi", now),
                Some(MoqPublishObject::new(
                    0,
                    START_MINUTES + minutes,
                    object_id,
                    b"Hi"
                )),
                "at {ms} ms"
            );
        }
    }

    #[test]
    fn test_objects() {
        use core::ptr; // hal::read! needs this and cpu
        use hal::cpu::{self, USART2};

        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        task_data.chat_mocha.publish_channel = Some(0); // the simulator has no EEPROM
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
        assert!(receiver.recv() == print_msg(b"", b"> Hi")); // printed but not sent
        receive(Msg::MoqChannelStatus {
            channel_id: 0,
            state: MoqChannelState::Ready,
        });
        receive(Msg::TextInput { input });
        assert_eq!(hal::read!(USART2.dr), 0);
        assert!(receiver.recv() == print_msg(b"", b"> Hi")); // not sent without the time
        receive(Msg::CurrentTime { unix_ms: START_MS });
        receive(Msg::TextInput { input });
        assert_eq!(hal::read!(USART2.dr), u32::from(b'i'));
        assert!(receiver.recv() == print_msg(b"", b"> Hi"));
        assert!(receiver.recv() == Msg::None);

        // the longest text that can be entered is all sent, but the end is not printed
        let mut longest = Vec::new(0);
        while longest.len() < longest.capacity() {
            longest.push(b'x');
        }
        longest.data[longest.len() - 1] = b'y';
        receive(Msg::TextInput { input: longest });
        assert_eq!(hal::read!(USART2.dr), u32::from(b'y'));
        let Msg::PrintMsg { text } = receiver.recv() else {
            panic!("nothing printed");
        };
        assert_eq!(text.len(), 160);
        assert_eq!(text.data[..2], *b"> ");
        assert_eq!(text.data[2..], [b'x'; 158]);
        assert!(receiver.recv() == Msg::None);

        receive(Msg::MoqGotObject {
            channel_id: 0,
            group_id: 1,
            object_id: 0x2A,
        });
        assert_eq!(hal::read!(USART2.dr), 0x2A);
        assert!(receiver.recv() == Msg::None);

        // the payload is printed after the device id, and the longest one is cut off instead of
        // a panic
        for (channel_id, size, printed) in [
            (0, 0, 0),
            (0, 5, 5),
            (0, 157, 157),
            (0, 160, 157),
            (0, 200, 157),
            (1, 5, 5),
            (9, 5, 5),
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
            assert_eq!(text.data[..3], [b'0' + channel_id as u8, b'<', b' ']);
            assert_eq!(text.data[3..text.len()], payload.data[..printed]);
            assert!(receiver.recv() == Msg::None);
        }

        // objects for channels that do not exist are ignored
        for channel_id in [10, u16::MAX] {
            receive(Msg::MoqGotObject {
                channel_id,
                group_id: 1,
                object_id: 0x2B,
            });
            assert_ne!(hal::read!(USART2.dr), 0x2B);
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
