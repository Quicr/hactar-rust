//! The `chat_mocha_task` module contains the implementation of the MOCHA task.
//!
//! This task sets up the MoQ channels used for
//! [MOCHA chat](https://datatracker.ietf.org/doc/draft-jennings-moq-mocha-chat/) and keeps
//! track of their state. It publishes the text that the user enters, and gets and prints the
//! objects that NET reports.
//!
//! | Channel | Used for                                                             |
//! |---------|----------------------------------------------------------------------|
//! | 0       | publishes the roster track of this device                            |
//! | 1       | subscribes to the roster tracks of all the devices                   |
//! | 2       | publishes the chat track of this device                              |
//! | 3 to 4  | not used                                                             |
//! | 5 to 31 | each subscribes to the chat track of another device                  |
//!
//! Channels 5 to 31 are not set up at the start. When the roster of another device arrives, and
//! there is no channel for that device yet, it gets the first one that is free. It keeps that
//! channel until this CPU restarts.

use super::{Task, TaskData};
use crate::clock::Clock;
use crate::json::{
    CHAT_TYPE_EDIT, CHAT_TYPE_TEXT, Chat, Roster, RosterStatus, Scheme, decode_compressed_chat,
    decode_compressed_roster, encode_compressed_chat, encode_compressed_roster, push_integer,
};
use crate::metrics::Metrics;
use crate::moq::{
    MAX_NAMESPACE_FIELD_SIZE, MAX_NAMESPACE_FIELDS, MAX_TRACK_NAME_SIZE, MoqChannelState,
    MoqChannelType,
};
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::timer::{self, MicroSeconds};
use nstd::vec::Vec;
use nstd::{debug, error, info, warn};

/// Structure representing the MOCHA task.
pub struct ChatMochaTask {}

/// How the roster and chat messages of this device are sent. Both schemes can be received.
/// Devices with firmware that can not decode `Scheme::A` can not read what is sent with it.
const SEND_SCHEME: Scheme = Scheme::A;

/// The channel that publishes the roster track of this device.
const ROSTER_PUB_CHANNEL: u16 = 0;

/// The channel that subscribes to the roster tracks of all the devices.
const ROSTER_SUB_TRACKS_CHANNEL: u16 = 1;

/// The channel that publishes the chat track of this device.
const CHAT_PUB_CHANNEL: u16 = 2;

/// The first of the channels that subscribe to the chat track of another device.
const FIRST_CHAT_SUB_CHANNEL: u16 = 5;

/// The number of channels. The channel id is the index in the array of channels.
const NUM_CHANNELS: u16 = 32;

/// The number of channels that subscribe to a chat track, each for one device. These are all the
/// channels from `FIRST_CHAT_SUB_CHANNEL`.
const NUM_CHAT_SUB_CHANNELS: u16 = NUM_CHANNELS - FIRST_CHAT_SUB_CHANNEL;

/// How often the roster is published, in ms. A device that connects later may not get the ones
/// from before that.
const ROSTER_INTERVAL_MS: u64 = 30_000;

/// Printed in front of the text that the user enters.
const OUTBOUND_PREFIX: &[u8] = b"> ";

/// Printed in front of messages when they come from the relay, after the device id
const INBOUND_PREFIX: &[u8] = b"< ";

/// The most digits in a device id
const MAX_ID_DIGITS: usize = 10;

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

/// The longest display name
const MAX_NAME_SIZE: usize = NAME_PREFIX.len() + MAX_ID_DIGITS;

/// Size of a device id in hex
const HEX_ID_SIZE: usize = 8;

#[derive(Copy, Clone)]
struct Channel {
    state: MoqChannelState,
}

pub struct Data {
    channels: [Channel; NUM_CHANNELS as usize],
    /// The device that each of the channels from `FIRST_CHAT_SUB_CHANNEL` is for, or `None` if the
    /// channel is free.
    chat_devices: [Option<u32>; NUM_CHAT_SUB_CHANNELS as usize],
    relay_ready: bool,
    /// The id of this device, from when the relay last became ready.
    device_id: u32,
    /// The next channel to set up, or `NUM_CHANNELS` if there are none left to set up.
    next_setup: u16,
    clock: Clock,
    /// The group of the last object published.
    group_id: u64,
    /// The id for the next object in that group.
    next_object_id: u64,
    /// When the roster was last published on this connection to the relay, in ms since 1970.
    roster_sent_ms: Option<u64>,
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
            chat_devices: [None; NUM_CHAT_SUB_CHANNELS as usize],
            relay_ready: false,
            device_id: 0,
            next_setup: NUM_CHANNELS,
            clock: Clock::new(),
            group_id: 0,
            next_object_id: 0,
            roster_sent_ms: None,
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

    /// Starts setting up all the channels that are used, which the task then does one at a time.
    /// The devices found before keep their channels.
    fn start_setup(&mut self, device_id: u32) {
        self.device_id = device_id;
        // NET may have restarted and forgotten the channels
        for channel in &mut self.channels {
            channel.state = MoqChannelState::Unused;
        }
        self.next_setup = 0;
        self.roster_sent_ms = None;
        self.relay_ready = true;
    }

    /// Stops setting up channels and publishing the roster, for when the relay is not ready.
    fn stop_setup(&mut self) {
        self.relay_ready = false;
    }

    /// Makes sure that there is a channel for the chat track of the device that sent this roster.
    /// The task sets up the channel later. If the channel failed before, it is set up again.
    fn use_roster(&mut self, roster: &Roster) {
        if roster.status != RosterStatus::Active || roster.dev_id == self.device_id {
            return;
        }

        let position = |wanted: Option<u32>| self.chat_devices.iter().position(|d| *d == wanted);
        let Some(index) = position(Some(roster.dev_id)).or_else(|| position(None)) else {
            warn!("ChatMocha has no free channel for device {}", roster.dev_id);
            return;
        };
        let channel_id = FIRST_CHAT_SUB_CHANNEL + index as u16; // less than `NUM_CHANNELS`
        let channel = &mut self.channels[usize::from(channel_id)];
        if self.chat_devices[index].is_some() && channel.state != MoqChannelState::Error {
            return;
        }

        self.chat_devices[index] = Some(roster.dev_id);
        channel.state = MoqChannelState::Unused;
        self.next_setup = self.next_setup.min(channel_id);
    }

    /// The id of the device whose chat track this channel subscribes to, or `None` if it is not
    /// used for that. The channel id can come from the NET CPU.
    fn device_of_chat_sub(&self, channel_id: u16) -> Option<u32> {
        let index = channel_id.checked_sub(FIRST_CHAT_SUB_CHANNEL)?;
        *self.chat_devices.get(usize::from(index))?
    }

    /// Sets up the next channel, and returns the message for that, or `None` if there are none
    /// left to set up.
    fn setup_next(&mut self) -> Option<Msg> {
        while self.relay_ready && self.next_setup < NUM_CHANNELS {
            let channel_id = self.next_setup;
            self.next_setup += 1;
            match channel_id {
                ROSTER_PUB_CHANNEL => return Some(self.setup_roster_pub()),
                ROSTER_SUB_TRACKS_CHANNEL => return Some(self.setup_roster_sub_tracks()),
                CHAT_PUB_CHANNEL => return Some(self.setup_chat_pub()),
                _ => {
                    // This can go back to a channel, so do not set up the ones after it again
                    let is_unused =
                        self.channels[usize::from(channel_id)].state == MoqChannelState::Unused;
                    if let Some(dev_id) = self.device_of_chat_sub(channel_id)
                        && is_unused
                    {
                        return Some(self.setup_chat_sub(channel_id, dev_id));
                    }
                }
            }
        }
        None
    }

    /// Sets up the channel that publishes the roster track of this device, and returns the
    /// message for that.
    fn setup_roster_pub(&mut self) -> Msg {
        self.set_state(ROSTER_PUB_CHANNEL, MoqChannelState::Pending);
        setup_track(
            ROSTER_PUB_CHANNEL,
            MoqChannelType::Publish,
            b"roster",
            ROSTER_NAME_PREFIX,
            self.device_id,
        )
    }

    /// Sets up the channel that subscribes to the roster tracks of all the devices, and returns
    /// the message for that.
    fn setup_roster_sub_tracks(&mut self) -> Msg {
        self.set_state(ROSTER_SUB_TRACKS_CHANNEL, MoqChannelState::Pending);
        Msg::MoqSetupChannel {
            channel_id: ROSTER_SUB_TRACKS_CHANNEL,
            channel_type: MoqChannelType::SubscribeTracks,
            // without the client id, this is the start of the namespace of every roster track
            namespace: track_namespace(b"roster", b""),
            track_name: Vec::new(0),
        }
    }

    /// Sets up the channel that publishes the chat track of this device, and returns the
    /// message for that.
    fn setup_chat_pub(&mut self) -> Msg {
        self.set_state(CHAT_PUB_CHANNEL, MoqChannelState::Pending);
        setup_track(
            CHAT_PUB_CHANNEL,
            MoqChannelType::Publish,
            b"chat",
            CHAT_NAME_PREFIX,
            self.device_id,
        )
    }

    /// Sets up a channel that subscribes to the chat track of the device with id `dev_id`, and
    /// returns the message for that.
    fn setup_chat_sub(&mut self, channel_id: u16, dev_id: u32) -> Msg {
        self.set_state(channel_id, MoqChannelState::Pending);
        debug!(
            "ChatMocha sets up chat subscribe channel {} for the chat of device {}",
            channel_id, dev_id
        );
        setup_track(
            channel_id,
            MoqChannelType::Subscribe,
            b"chat",
            CHAT_NAME_PREFIX,
            dev_id,
        )
    }

    /// Makes the message that publishes the roster. This returns `None` if that was already done in
    /// the last `ROSTER_INTERVAL_MS`, or if it has to wait for the relay, for the channels to be set
    /// up or for the time.
    ///
    /// The MOCHA chat draft does not say what the ids of a roster object are. Each one replaces
    /// the one before it, so each one is in a new group, and the group id is the time in ms.
    fn publish_roster(&mut self) -> Option<Msg> {
        if !self.relay_ready || self.next_setup < NUM_CHANNELS {
            return None;
        }
        let now_ms = self.clock.unix_ms()?;
        // NET can also correct the time backwards
        if let Some(sent_ms) = self.roster_sent_ms
            && now_ms.abs_diff(sent_ms) < ROSTER_INTERVAL_MS
        {
            return None;
        }
        self.roster_sent_ms = Some(now_ms);
        let joined_at_ms = *self.joined_at_ms.get_or_insert(now_ms);

        // TODO get the user id and the display name from the configuration
        let id = self.device_id;
        let name = display_name(id);
        let name = &name.data[..name.len()];
        let Some(payload) = encode_compressed_roster(
            SEND_SCHEME,
            id,
            name,
            id,
            joined_at_ms,
            RosterStatus::Active,
        ) else {
            error!("ChatMocha roster is too long, not sent");
            return None;
        };
        Some(Msg::MoqPublishObject {
            channel_id: ROSTER_PUB_CHANNEL,
            group_id: now_ms,
            object_id: 0,
            payload,
        })
    }

    /// Makes the message that publishes `text` on the chat track of this device, or returns
    /// `None` if it can not be sent now.
    ///
    /// The channel only has to be set up, not ready, as NET keeps objects that it can not publish
    /// yet.
    ///
    /// As in sections 3.4 and 3.5 of the MOCHA chat draft, the group id is the NTP time in
    /// minutes, and the object ids in each group count up from 0.
    ///
    /// `random` is a random number for the message id.
    ///
    /// TODO If the UI restarts and publishes again in the same minute, it uses the same ids again.
    fn publish_text(&mut self, text: &[u8], random: u128, now: MicroSeconds) -> Option<Msg> {
        if self.channels[usize::from(CHAT_PUB_CHANNEL)].state == MoqChannelState::Unused {
            warn!("ChatMocha chat channel is not set up, text not sent");
            return None;
        }

        self.clock.update(now);
        let (Some(minutes), Some(now_ms)) = (self.clock.ntp_minutes(), self.clock.unix_ms()) else {
            warn!("ChatMocha has no time from NET, text not sent");
            return None;
        };

        // TODO get the user id and the display name from the configuration
        let id = self.device_id;
        let name = display_name(id);
        let name = &name.data[..name.len()];
        let Some(payload) =
            encode_compressed_chat(SEND_SCHEME, uuid_v4(random), id, name, id, now_ms, text)
        else {
            warn!(
                "ChatMocha text of length {} is too long for a message, not sent",
                text.len()
            );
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
            channel_id: CHAT_PUB_CHANNEL,
            group_id: self.group_id,
            object_id,
            payload,
        })
    }
}

/// Information about the MOCHA task.
const CHAT_MOCHA_TASK_INFO: TaskInfo = TaskInfo {
    name: b"ChatMoch",
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 4_096, // making a random message id in recv takes about 2_600
};

/// The namespace of a track. The client id is the last field.
fn track_namespace(
    service: &[u8],
    client_id: &[u8],
) -> [Vec<u8, MAX_NAMESPACE_FIELD_SIZE>; MAX_NAMESPACE_FIELDS] {
    let fields: [&[u8]; MAX_NAMESPACE_FIELDS] = [
        b"mocha_v1",
        PROVIDER,
        ORG_ID,
        service,
        TEAM_ID,
        CHANNEL_ID,
        client_id,
    ];
    fields.map(to_vec)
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

    let mut track_name = to_vec::<MAX_TRACK_NAME_SIZE>(name_prefix);
    for byte in id {
        track_name.push(byte);
    }

    Msg::MoqSetupChannel {
        channel_id,
        channel_type,
        namespace: track_namespace(service, &id),
        track_name,
    }
}

/// The display name of the device with this id.
fn display_name(dev_id: u32) -> Vec<u8, MAX_NAME_SIZE> {
    let mut name = to_vec(NAME_PREFIX);
    push_integer(&mut name, u64::from(dev_id)); // this always fits
    name
}

/// Makes a version 4 UUID from a random number, by setting the bits for the version and variant.
fn uuid_v4(random: u128) -> u128 {
    random & !(0xF << 76) & !(0b11 << 62) | (4 << 76) | (0b10 << 62)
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

/// Handles a message from the chat track of the device with id `dev_id`, and returns what to print
/// for it, or `None` if there is nothing to print.
///
/// An edit is printed like a new message, as there is no way to change what was printed before.
fn chat_to_print(payload: &[u8], dev_id: u32) -> Option<Msg> {
    let mut buffer = Vec::new(0);
    let Some(chat) = decode_compressed_chat(payload, &mut buffer) else {
        error!(
            "ChatMocha got an invalid message from device {}, length {}",
            dev_id,
            payload.len()
        );
        return None;
    };
    log_chat(&chat);
    // the draft says that the device has to be the one in the track name
    if chat.dev_id != dev_id {
        warn!(
            "ChatMocha ignored a message from device {} on the track of device {}",
            chat.dev_id, dev_id
        );
        return None;
    }

    match (chat.message_type, &chat.text) {
        (CHAT_TYPE_TEXT | CHAT_TYPE_EDIT, Some(text)) => {
            let mut prefix = Vec::<u8, { MAX_ID_DIGITS + INBOUND_PREFIX.len() }>::new(0);
            push_integer(&mut prefix, u64::from(dev_id)); // this always fits
            for byte in INBOUND_PREFIX {
                prefix.push(*byte);
            }
            Some(print_msg(
                &prefix.data[..prefix.len()],
                &text.data[..text.len()],
            ))
        }
        _ => None, // the log has the type
    }
}

/// Logs a chat message, without the text.
fn log_chat(chat: &Chat) {
    info!(
        "ChatMocha message: id {} type {} time {} user {} device {} name {}",
        chat.msg_id, chat.message_type, chat.time_ms, chat.user_id, chat.dev_id, chat.display_name
    );
}

/// Logs a roster. `own_dev_id` is the id of this device, so that its own roster can be marked.
fn log_roster(roster: &Roster, own_dev_id: u32) {
    let status: &[u8] = match roster.status {
        RosterStatus::Active => b"active",
        RosterStatus::Departed => b"departed",
    };
    let own: &[u8] = if roster.dev_id == own_dev_id {
        b" (this device)"
    } else {
        b""
    };
    let name: &[u8] = &roster.display_name.data[..roster.display_name.len()];
    info!(
        "ChatMocha roster: user {} device {} name {} joined {} status {}{}",
        roster.user_id, roster.dev_id, name, roster.joined_at_ms, status, own
    );
}

/// Sends `msg` to another task, and logs what it is first.
fn send(sender: &mut crate::mpsc::Sender<Msg>, msg: Msg) {
    match &msg {
        Msg::MoqSetupChannel {
            channel_id,
            channel_type,
            ..
        } => match *channel_id {
            ROSTER_PUB_CHANNEL => debug!("ChatMocha sends setup of the roster publish channel"),
            ROSTER_SUB_TRACKS_CHANNEL => {
                debug!("ChatMocha sends setup of the roster subscribe tracks channel")
            }
            CHAT_PUB_CHANNEL => debug!("ChatMocha sends setup of the chat publish channel"),
            // `setup_chat_sub` also logs the device
            _ => debug!(
                "ChatMocha sends MoqSetupChannel channel {} type {}",
                *channel_id, *channel_type as u8
            ),
        },
        Msg::MoqPublishObject { channel_id, .. } => {
            debug!("ChatMocha sends MoqPublishObject channel {}", *channel_id)
        }
        Msg::MoqGetObject { channel_id, .. } => {
            debug!("ChatMocha sends MoqGetObject channel {}", *channel_id)
        }
        Msg::PrintMsg { .. } => debug!("ChatMocha sends PrintMsg"),
        _ => debug!("ChatMocha sends another message"),
    }
    sender.send(msg);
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
            send(sender, print_msg(OUTBOUND_PREFIX, text));

            let random = task_data.random.u128();
            if let Some(message) =
                task_data
                    .chat_mocha
                    .publish_text(text, random, timer::current_time())
            {
                send(sender, message);
            }
        }
        Msg::MoqGotObject {
            channel_id,
            group_id,
            object_id,
        } if *channel_id == ROSTER_SUB_TRACKS_CHANNEL
            || task_data
                .chat_mocha
                .device_of_chat_sub(*channel_id)
                .is_some() =>
        {
            send(
                sender,
                Msg::MoqGetObject {
                    channel_id: *channel_id,
                    group_id: *group_id,
                    object_id: *object_id,
                },
            );
        }
        Msg::MoqObject {
            channel_id,
            payload,
            ..
        } => {
            let data = &mut task_data.chat_mocha;
            let payload = &payload.data[..payload.len()];
            if *channel_id == ROSTER_SUB_TRACKS_CHANNEL {
                match decode_compressed_roster(payload) {
                    Some(roster) => {
                        log_roster(&roster, data.device_id);
                        data.use_roster(&roster);
                    }
                    None => error!("ChatMocha got an invalid roster, length {}", payload.len()),
                }
            } else if let Some(device_id) = data.device_of_chat_sub(*channel_id) {
                if let Some(message) = chat_to_print(payload, device_id) {
                    send(sender, message);
                }
            } else {
                warn!("ChatMocha object for unknown channel {}", *channel_id);
            }
        }
        _ => {}
    }
}

impl Task for ChatMochaTask {
    /// Method to execute the MOCHA task.
    /// Keeps the clock running, and sets up the next channel, or publishes the roster if it is time
    /// for that and there is no channel left. This only sends one message each time, as all of them do not fit in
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

        if let Some(message) = data.setup_next().or_else(|| data.publish_roster()) {
            send(sender, message);
        }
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

    /// The random number for the message ids
    const RANDOM: u128 = 0x1234;

    /// The payload of a message from this device
    fn chat(dev_id: u32, time_ms: u64, text: &[u8]) -> std::vec::Vec<u8> {
        let name = std::format!("Device {dev_id}");
        let id = uuid_v4(RANDOM);
        let name = name.as_bytes();
        let payload =
            encode_compressed_chat(Scheme::A, id, dev_id, name, dev_id, time_ms, text).unwrap();
        payload.data[..payload.len()].to_vec()
    }

    #[test]
    fn test_uuid_v4() {
        assert_eq!(uuid_v4(0), 0x00000000_0000_4000_8000_000000000000);
        assert_eq!(uuid_v4(u128::MAX), 0xffffffff_ffff_4fff_bfff_ffffffffffff);
    }

    #[test]
    fn test_setup_channels() {
        use MoqChannelType::{Publish, Subscribe, SubscribeTracks};
        let mut data = Data::new();
        data.device_id = 7;

        let message = data.setup_roster_pub();
        assert_eq!(channel_type(&message), Some(Publish));
        check_setup(message, 0, "roster", "00000007", "user_00000007");

        // for all the devices, so there is no client id or track name
        let message = data.setup_roster_sub_tracks();
        assert_eq!(channel_type(&message), Some(SubscribeTracks));
        check_setup(message, 1, "roster", "", "");

        let message = data.setup_chat_pub();
        assert_eq!(channel_type(&message), Some(Publish));
        check_setup(message, 2, "chat", "00000007", "msg_v1_00000007");

        let message = data.setup_chat_sub(8, 3);
        assert_eq!(channel_type(&message), Some(Subscribe));
        check_setup(message, 8, "chat", "00000003", "msg_v1_00000003");

        for (i, channel) in data.channels.iter().enumerate() {
            let is_set_up = [0, 1, 2, 8].contains(&i);
            assert_eq!(channel.state == MoqChannelState::Pending, is_set_up);
        }
    }

    fn roster(dev_id: u32) -> Roster {
        Roster {
            user_id: dev_id,
            display_name: to_vec(b"Device"),
            dev_id,
            joined_at_ms: 5,
            status: RosterStatus::Active,
        }
    }

    #[test]
    fn test_roster_while_not_ready() {
        // a roster can still arrive after the relay went away, and is used when it is back
        let mut data = Data::new();
        data.start_setup(7);
        data.stop_setup();
        data.use_roster(&roster(3));
        assert!(data.setup_next().is_none());
        data.start_setup(7);
        for channel_id in 0..3 {
            let message = data.setup_next().unwrap();
            assert!(
                matches!(message, Msg::MoqSetupChannel { channel_id: id, .. } if id == channel_id)
            );
        }
        check_setup(
            data.setup_next().unwrap(),
            5,
            "chat",
            "00000003",
            "msg_v1_00000003",
        );
        assert!(data.setup_next().is_none());
    }

    #[test]
    fn test_setup_order() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();

        // Runs the task once, and checks that it set up this channel for the device with this
        // digit as the id, or 0 if there is no track name, or that it sent nothing.
        let mut check_next = |task_data: &mut TaskData, expected: Option<(usize, u8)>| {
            let before = task_data.chat_mocha.channels;
            ChatMochaTask {}.run(&mut sender, &mut bsp, task_data, &mut metrics);
            let sent = match receiver.recv() {
                Msg::MoqSetupChannel {
                    channel_id,
                    track_name,
                    ..
                } => {
                    let name = &track_name.data[..track_name.len()];
                    Some((usize::from(channel_id), name.last().copied().unwrap_or(0)))
                }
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

        // nothing is subscribed to at the start, except for the rosters
        task_data.chat_mocha.start_setup(7);
        check_next(&mut task_data, Some((0, b'7')));
        check_next(&mut task_data, Some((1, 0)));
        check_next(&mut task_data, Some((2, b'7')));
        check_next(&mut task_data, None); // there is no time yet, so no roster

        // each new device gets the next channel
        task_data.chat_mocha.use_roster(&roster(4));
        task_data.chat_mocha.use_roster(&roster(2));
        check_next(&mut task_data, Some((5, b'4')));
        check_next(&mut task_data, Some((6, b'2')));
        check_next(&mut task_data, None);
        // the same devices again, this device, and one that left
        for dev_id in [4, 2, 7] {
            task_data.chat_mocha.use_roster(&roster(dev_id));
        }
        task_data.chat_mocha.use_roster(&Roster {
            status: RosterStatus::Departed,
            ..roster(8)
        });
        check_next(&mut task_data, None);

        // a channel that failed is only set up again when there is another roster, and the one
        // after it is not
        task_data.chat_mocha.set_state(5, MoqChannelState::Error);
        check_next(&mut task_data, None);
        task_data.chat_mocha.use_roster(&roster(4));
        assert_eq!(
            task_data.chat_mocha.channels[5].state,
            MoqChannelState::Unused
        );
        check_next(&mut task_data, Some((5, b'4')));
        check_next(&mut task_data, None);

        // 25 more devices use all the channels up to 31, and there is none for the ones after that
        let digit = |dev_id: usize| to_hex(dev_id as u32)[HEX_ID_SIZE - 1];
        for dev_id in 100..127 {
            task_data.chat_mocha.use_roster(&roster(dev_id));
        }
        for channel_id in 7..32 {
            check_next(&mut task_data, Some((channel_id, digit(channel_id + 93))));
        }
        check_next(&mut task_data, None);

        // the relay stops being ready part way through, and then it starts from the beginning
        task_data.chat_mocha.start_setup(7);
        check_next(&mut task_data, Some((0, b'7')));
        check_next(&mut task_data, Some((1, 0)));
        task_data.chat_mocha.stop_setup();
        check_next(&mut task_data, None);
        // the devices keep their channels
        task_data.chat_mocha.start_setup(7);
        for expected in [(0, b'7'), (1, 0), (2, b'7'), (5, b'4'), (6, b'2')] {
            check_next(&mut task_data, Some(expected));
        }
        for channel_id in 7..32 {
            check_next(&mut task_data, Some((channel_id, digit(channel_id + 93))));
        }
        check_next(&mut task_data, None);

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_roster_objects() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        let mut receive =
            |msg: Msg| recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);

        // the roster of each device is got from NET, as for the chat of the other devices
        receive(Msg::MoqGotObject {
            channel_id: ROSTER_SUB_TRACKS_CHANNEL,
            group_id: 1,
            object_id: 0x2A,
        });
        assert!(
            receiver.recv()
                == Msg::MoqGetObject {
                    channel_id: ROSTER_SUB_TRACKS_CHANNEL,
                    group_id: 1,
                    object_id: 0x2A,
                }
        );
        assert!(receiver.recv() == Msg::None);

        // a valid roster is not printed, and the channel is set up later
        let json = br#"{"user_id":1,"display_name":"Device 1","dev_id":1,"joined_at":5,"status":"active"}"#;
        receive(Msg::MoqObject {
            channel_id: ROSTER_SUB_TRACKS_CHANNEL,
            group_id: 1,
            object_id: 0,
            payload: to_vec(json),
        });
        assert!(receiver.recv() == Msg::None);

        // one that is not valid is not printed either
        receive(Msg::MoqObject {
            channel_id: ROSTER_SUB_TRACKS_CHANNEL,
            group_id: 1,
            object_id: 1,
            payload: to_vec(b"{"),
        });
        assert!(receiver.recv() == Msg::None);

        // one that is compressed
        let payload =
            encode_compressed_roster(Scheme::A, 2, b"Device 2", 2, 5, RosterStatus::Active);
        receive(Msg::MoqObject {
            channel_id: ROSTER_SUB_TRACKS_CHANNEL,
            group_id: 1,
            object_id: 2,
            payload: payload.unwrap(),
        });
        assert!(receiver.recv() == Msg::None);

        // only the devices with a valid one got a channel
        let devices = task_data.chat_mocha.chat_devices;
        assert_eq!(devices[..2], [Some(1), Some(2)]);
        assert!(devices[2..].iter().all(|device| device.is_none()));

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
        for channel_id in (0..NUM_CHANNELS).filter(|id| *id != 2) {
            data.set_state(channel_id, MoqChannelState::Ready);
        }
        assert!(data.publish_text(b"Hi", RANDOM, now).is_none());

        // The channel only has to be set up. Text that was not sent did not use up an object id.
        for (object_id, state) in [
            MoqChannelState::Pending,
            MoqChannelState::Ready,
            MoqChannelState::Error,
        ]
        .into_iter()
        .enumerate()
        {
            data.set_state(2, state);
            let expected = publish(
                2,
                START_MINUTES,
                object_id as u64,
                &chat(0, START_MS, b"Hi"),
            );
            assert!(data.publish_text(b"Hi", RANDOM, now) == Some(expected));
        }
        // text that is too long is not sent, and does not use up an object id
        assert!(data.publish_text(&[b'x'; 204], RANDOM, now).is_none());
        let longest = [b'x'; 203];
        let expected = publish(2, START_MINUTES, 3, &chat(0, START_MS, &longest));
        assert!(data.publish_text(&longest, RANDOM, now) == Some(expected));

        // any device can publish, even if no other device has a channel for it
        for device_id in [0, 5, 6, 10, 999_999] {
            data.device_id = device_id;
            assert!(data.publish_text(b"Hi", RANDOM, now).is_some());
        }
        // also with the longest ids and text that can be entered
        data.device_id = u32::MAX;
        assert!(data.publish_text(&[b'x'; 160], RANDOM, now).is_some());
    }

    /// The payload of the roster of this device
    fn roster_payload(dev_id: u32, joined_at_ms: u64) -> std::vec::Vec<u8> {
        let name = std::format!("Device {dev_id}");
        let (name, status) = (name.as_bytes(), RosterStatus::Active);
        let payload =
            encode_compressed_roster(Scheme::A, dev_id, name, dev_id, joined_at_ms, status)
                .unwrap();
        payload.data[..payload.len()].to_vec()
    }

    #[test]
    fn test_publish_roster() {
        /// Checks that the roster is published now with this group id and time of joining, or
        /// that it is not published
        fn check(data: &mut Data, expected: Option<(u64, u64)>) {
            let expected = expected.map(|(group_id, joined_at)| {
                publish(0, group_id, 0, &roster_payload(3, joined_at))
            });
            assert!(data.publish_roster() == expected);
        }
        let now = MicroSeconds(0);
        let mut data = Data::new();
        check(&mut data, None); // the relay is not ready

        // it waits for the channels to be set up and for the time
        data.start_setup(3);
        check(&mut data, None);
        data.next_setup = NUM_CHANNELS; // all of them are set up
        check(&mut data, None);
        data.clock.set(START_MS, now);
        check(&mut data, Some((START_MS, START_MS)));
        check(&mut data, None);

        // it is sent again after 30 s, and if the time changes a lot
        for (ms, is_sent) in [(29_999, false), (30_000, true), (59_999, false), (0, true)] {
            data.clock.set(START_MS + ms, now);
            check(&mut data, is_sent.then_some((START_MS + ms, START_MS)));
        }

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
        let payload = roster_payload(u32::MAX, START_MS);
        let expected = publish(0, START_MS + 5000, 0, &payload);
        assert!(data.publish_roster() == Some(expected));
    }

    #[test]
    fn test_ids() {
        const SECOND: u64 = 1_000_000;
        const HOUR: u64 = 3600 * SECOND;
        // the timer is not at 0 when the time arrives
        const TIMER_START: u64 = 3000 * SECOND;
        let mut data = Data::new();
        data.set_state(2, MoqChannelState::Ready);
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
            let payload = chat(0, START_MS + seconds * 1000, b"Hi");
            let expected = publish(2, START_MINUTES + minutes, object_id, &payload);
            assert!(
                data.publish_text(b"Hi", RANDOM, now) == Some(expected),
                "at {seconds} seconds"
            );
        }
    }

    #[test]
    fn test_time_changes() {
        let now = MicroSeconds(0);
        let mut data = Data::new();
        data.set_state(2, MoqChannelState::Ready);

        // there is no time yet, and one that is too big does not count
        assert!(data.publish_text(b"Hi", RANDOM, now).is_none());
        data.clock.set(u64::MAX, now);
        assert!(data.publish_text(b"Hi", RANDOM, now).is_none());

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
            let payload = chat(0, START_MS + ms, b"Hi");
            let expected = publish(2, START_MINUTES + minutes, object_id, &payload);
            assert!(
                data.publish_text(b"Hi", RANDOM, now) == Some(expected),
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
        crate::tasks::random_task::init(&mut bsp, &mut task_data);
        task_data.chat_mocha.device_id = 0;
        // one channel is free
        let devices = &mut task_data.chat_mocha.chat_devices;
        devices[..4].copy_from_slice(&[Some(1), Some(2), None, Some(12)]);
        devices[26] = Some(u32::MAX); // the last one
        let mut receive =
            |msg: Msg| recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);

        let input = to_vec(b"Hi");
        receive(Msg::TextInput { input });
        assert!(receiver.recv() == print_msg(b"", b"> Hi")); // printed but not sent
        assert!(receiver.recv() == Msg::None);
        receive(Msg::MoqChannelStatus {
            channel_id: 2,
            state: MoqChannelState::Ready,
        });
        receive(Msg::TextInput { input });
        assert!(receiver.recv() == print_msg(b"", b"> Hi")); // not sent without the time
        assert!(receiver.recv() == Msg::None);
        receive(Msg::CurrentTime { unix_ms: START_MS });
        receive(Msg::TextInput { input });
        assert!(receiver.recv() == print_msg(b"", b"> Hi"));
        let Msg::MoqPublishObject {
            channel_id: 2,
            group_id: START_MINUTES,
            object_id: 0,
            payload,
        } = receiver.recv()
        else {
            panic!("not published");
        };
        assert_eq!(payload.data[0], b'A');
        let mut buffer = Vec::new(0);
        let sent = decode_compressed_chat(&payload.data[..payload.len()], &mut buffer).unwrap();
        assert_eq!(sent.msg_id.len(), 32);
        assert_eq!(sent.msg_id[12], b'4'); // a version 4 UUID
        assert_eq!(sent.message_type, CHAT_TYPE_TEXT);
        assert_eq!((sent.user_id, sent.dev_id), (0, 0));
        let text = sent.text.unwrap();
        assert_eq!(text.data[..text.len()], *b"Hi");
        assert!(receiver.recv() == Msg::None);

        // the longest text that can be entered is printed, except for the end, and all of it is sent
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
        let Msg::MoqPublishObject { payload, .. } = receiver.recv() else {
            panic!("not published");
        };
        let mut buffer = Vec::new(0);
        let sent = decode_compressed_chat(&payload.data[..payload.len()], &mut buffer).unwrap();
        assert!(sent.text == Some(longest));
        assert!(receiver.recv() == Msg::None);

        receive(Msg::MoqGotObject {
            channel_id: 6,
            group_id: 1,
            object_id: 0x2A,
        });
        let get = Msg::MoqGetObject {
            channel_id: 6,
            group_id: 1,
            object_id: 0x2A,
        };
        assert!(receiver.recv() == get);
        assert!(receiver.recv() == Msg::None);

        // the text is printed after the device id
        let object = |channel_id: u16, payload: &[u8]| Msg::MoqObject {
            channel_id,
            group_id: 1,
            object_id: 1,
            payload: to_vec(payload),
        };
        for (channel_id, dev_id, text, printed) in [
            (6, 2, "", "2< "),
            (6, 2, "Hello", "2< Hello"),
            (5, 1, "a\"b", "1< a\"b"),
            (8, 12, "Hello", "12< Hello"),
        ] {
            receive(object(channel_id, &chat(dev_id, START_MS, text.as_bytes())));
            assert!(receiver.recv() == print_msg(b"", printed.as_bytes()));
            assert!(receiver.recv() == Msg::None);
        }

        // a compressed one is printed the same way
        let payload = encode_compressed_chat(
            Scheme::A,
            uuid_v4(RANDOM),
            2,
            b"Device 2",
            2,
            START_MS,
            b"Hello",
        )
        .unwrap();
        receive(object(6, &payload.data[..payload.len()]));
        assert!(receiver.recv() == print_msg(b"", b"2< Hello"));
        assert!(receiver.recv() == Msg::None);

        // an edit and the longest device id, and then ones that are not printed: a delete, a type
        // that is not known, a text message without text, another device, and plain text
        for (channel_id, json, printed) in [
            (
                6,
                r#"{"msgId":"a","type":2,"ts":1,"sender":{"userId":2,"displayName":"","devId":2},"content":{"body":"Hi"}}"#,
                Some("2< Hi"),
            ),
            (
                31,
                r#"{"msgId":"a","type":1,"ts":1,"sender":{"userId":2,"displayName":"","devId":4294967295},"content":{"body":"Hi"}}"#,
                Some("4294967295< Hi"),
            ),
            (
                6,
                r#"{"msgId":"a","type":3,"ts":1,"sender":{"userId":2,"displayName":"","devId":2},"content":{"body":"Hi"}}"#,
                None,
            ),
            (
                6,
                r#"{"msgId":"a","type":9,"ts":1,"sender":{"userId":2,"displayName":"","devId":2},"content":{"body":"Hi"}}"#,
                None,
            ),
            (
                6,
                r#"{"msgId":"a","type":1,"ts":1,"sender":{"userId":2,"displayName":"","devId":2}}"#,
                None,
            ),
            (
                6,
                r#"{"msgId":"a","type":1,"ts":1,"sender":{"userId":2,"displayName":"","devId":1},"content":{"body":"Hi"}}"#,
                None,
            ),
            (6, "Hello", None),
        ] {
            receive(object(channel_id, json.as_bytes()));
            if let Some(printed) = printed {
                assert!(receiver.recv() == print_msg(b"", printed.as_bytes()));
            }
            assert!(receiver.recv() == Msg::None, "{json}");
        }

        // objects for the tracks of this device, and for channels that are free, not used or do not
        // exist, are ignored
        for channel_id in [0, 2, 3, 4, 7, 32, u16::MAX] {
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
        assert_eq!(data.channels.len(), 32);
        assert!(
            data.channels
                .iter()
                .all(|channel| channel.state == MoqChannelState::Unused)
        );

        data.set_state(0, MoqChannelState::Pending);
        data.set_state(31, MoqChannelState::Ready);
        assert_eq!(data.channels[0].state, MoqChannelState::Pending);
        assert_eq!(data.channels[1].state, MoqChannelState::Unused);
        assert_eq!(data.channels[31].state, MoqChannelState::Ready);

        // channel ids that are too big must not panic
        data.set_state(32, MoqChannelState::Ready);
        data.set_state(u16::MAX, MoqChannelState::Ready);
    }
}
