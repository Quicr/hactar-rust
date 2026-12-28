//! The `chat_mocha_task` module contains the implementation of the MOCHA task.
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
use hal::timer::{self, MicroSeconds};
use nstd::vec::Vec;
use nstd::{error, warn};

/// Structure representing the MOCHA task.
pub struct ChatMochaTask {}

/// The number of channels. Channel ids are the index in the array of channels.
const NUM_CHANNELS: usize = 10;

/// The channel id of the track that this device publishes its chat messages on.
const CHAT_CHANNEL_ID: u16 = 0;

/// Printed in front of the text that the user enters.
const OUTBOUND_PREFIX: &[u8] = b"> ";

/// Printed in front of messages when they come from the relay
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

/// The seconds from 1900, where NTP time starts, to 1970.
const NTP_TO_UNIX_SECONDS: u64 = 2_208_988_800;

/// Keeps the real time, for the group ids. NET sends the time, and in between this counts on
/// with the hardware timer.
struct Clock {
    last_update: MicroSeconds,
    /// Microseconds since 1970, or `None` if NET has not sent the time yet.
    unix_us: Option<u64>,
}

impl Clock {
    /// Sets the time to the one from NET. One that is too big to be real is ignored.
    fn set(&mut self, unix_ms: u64, now: MicroSeconds) {
        if let Some(unix_us) = unix_ms.checked_mul(1000) {
            self.unix_us = Some(unix_us);
            self.last_update = now;
        }
    }

    /// Call this at least once an hour, as the hardware timer wraps around every hour.
    fn update(&mut self, now: MicroSeconds) {
        let elapsed = now.sub(self.last_update).as_u64();
        self.unix_us = self.unix_us.map(|time| time.saturating_add(elapsed));
        self.last_update = now;
    }

    /// The NTP time in minutes, so since 1900.
    fn ntp_minutes(&self) -> Option<u64> {
        self.unix_us
            .map(|time| (time / 1_000_000 + NTP_TO_UNIX_SECONDS) / 60)
    }
}

pub struct Data {
    channels: [Channel; NUM_CHANNELS],
    clock: Clock,
    /// The group of the last object published on the chat channel.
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
            clock: Clock {
                last_update: MicroSeconds(0),
                unix_us: None,
            },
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

    /// Makes the message that publishes `text` on the chat channel, or returns `None` if it
    /// can not be sent now.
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
        if self.channels[usize::from(CHAT_CHANNEL_ID)].state != MoqChannelState::Ready {
            warn!("ChatMocha channel is not ready, text not sent");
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
            CHAT_CHANNEL_ID,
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
            error!("ChatMocha could not read device ID from EEPROM");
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
        // NET only sends this when the status changes. Set up the channel every time, as
        // NET may have restarted and forgotten it.
        Msg::MoqRelayStatus(true) => {
            let state = start_chat_channel(&bsp.info);
            task_data.chat_mocha.set_state(CHAT_CHANNEL_ID, state);
        }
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
        } => {
            MoqGetObject::new(*channel_id, *group_id, *object_id).send();
        }
        Msg::MoqObject { payload, .. } => {
            sender.send(print_msg(INBOUND_PREFIX, &payload.data[..payload.len()]));
        }
        _ => {}
    }
}

impl Task for ChatMochaTask {
    /// Method to execute the MOCHA task.
    /// Keeps the clock running. Everything else is done when a message is received.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        task_data.chat_mocha.clock.update(timer::current_time());
    }

    /// Returns the information about the MOCHA task.
    fn info(&self) -> &'static TaskInfo {
        &CHAT_MOCHA_TASK_INFO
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
            task_data.chat_mocha.channels[0].state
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

    /// 2024-05-15 16:00 UTC, which is the start of minute 65412960 since 1900
    const START_MS: u64 = 1_715_788_800_000;
    const START_MINUTES: u64 = 65_412_960;

    #[test]
    fn test_publish_text() {
        let now = MicroSeconds(0);
        let mut data = Data::new();
        data.clock.set(START_MS, now);
        for state in [
            MoqChannelState::Unused,
            MoqChannelState::Pending,
            MoqChannelState::Error,
        ] {
            data.set_state(0, state);
            assert_eq!(data.publish_text(b"Hi", now), None);
        }
        // another channel being ready makes no difference
        data.set_state(1, MoqChannelState::Ready);
        assert_eq!(data.publish_text(b"Hi", now), None);

        // text that was not sent did not use up an object id
        data.set_state(0, MoqChannelState::Ready);
        assert_eq!(
            data.publish_text(b"Hi", now),
            Some(MoqPublishObject::new(0, START_MINUTES, 0, b"Hi"))
        );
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

        // the payload is printed with a prefix, for any channel, and the longest one is cut off
        // instead of a panic
        for (channel_id, size, printed) in [
            (0, 0, 0),
            (0, 5, 5),
            (0, 158, 158),
            (0, 160, 158),
            (0, 200, 158),
            (1, 5, 5),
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
            assert_eq!(text.data[..2], *b"< ");
            assert_eq!(text.data[2..text.len()], payload.data[..printed]);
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
