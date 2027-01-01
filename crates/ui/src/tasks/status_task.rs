//! The `status_task` module contains the implementation of the status task.
//!
//! This task tracks the status of the device and sets the LED to show it. It also shows
//! the time of day on the top row of the display, once NET has sent the time, and next to
//! it an error if WiFi or MoQ is not available.

// Color Design Info
//
// The goal we would like to get to is following but current code is not yet doing this.
//
// LED 1 Power and Network Status:
//
// * Everything is OK (Connected to MoQ + WiFi + Relay + AI) : Solid Blue
// * Connecting / Searching (WiFI or Moq) : Pulsing Blue
// * WiFi ok but no MoQ : Pulsing Orange
// * Network Error (bad credentials or no WiFi): Blinking Orange
// * Low Battery (<20%) overrides blue state: Solid Yellow
// * Charging: Pulsing Yellow
// * Critical Error (Unprogrammed/Fault): Solid Red
// * Critical Error (Hardware failure): Blinking Red
// * AI not connected/not working when user attempts to use it: Blinking Purple
//
//
// LED 2 User Activity & Notifications:
//
// Used to keep the device calm and reduce cognitive overload, keep this off most of the time except for following.
//
// * No messages / actions: Off
// * Unread messages/notification waiting: Blinking Blue
// * User error (no headset detected):  Pulsing Purple
// * Feedback for button pressed (confirmation device registered click) Solid Green when PTT or AI pressed
//
//
// For devices with only one LED:
//
// * Unread messages/notification waiting: Blinking Blue
// * User error (no headset detected): Pulsing Purple
// * Feedback for button pressed (confirmation device registered click) Solid Green when when PTT or AI pressed
//

use super::{Task, TaskData};
use crate::clock::Clock;
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use bsp::led::{self, Color};
use hal::timer::{self, MicroSeconds};
use nstd::vec::Vec;

/// Structure representing the status task.
pub struct StatusTask {}

/// The battery is low when its charge is less than this percentage.
#[allow(dead_code)] // TODO - remove once BatteryLevel is handled again
const BATTERY_LOW_PERCENT: u8 = 20;

/// How long the LED is on, and then off, when it blinks, in microseconds.
const BLINK_HALF_PERIOD_US: u64 = 500_000;

/// Information about the status task.
const STATUS_TASK_INFO: TaskInfo = TaskInfo {
    name: b"Status__",
    run_every_us: 100_000,
    time_budget_us: 1_000,
    mem_budget_bytes: 800,
};

pub struct Data {
    hardware_ok: bool,
    software_ok: bool,
    wifi_ok: bool,
    moq_ok: bool,
    ai_ok: bool,
    battery_low: bool,
    charging: bool,
    ptt_on: bool,
    ai_on: bool,
    have_message: bool,
    /// The color the LED was last set to, or `None` if it has not been set yet.
    led_color: Option<Color>,
    clock: Clock,
    /// The time, in seconds since 1970, and the network error that are on the display.
    shown: (Option<u64>, Option<&'static [u8]>),
}

impl Data {
    /// Creates a new `Data` instance. On boards with a NET CPU, WiFi and MoQ
    /// are down until it reports that they are up. Boards without one have
    /// nothing to report them, so they start as OK. Everything else is assumed
    /// to be OK until something reports that it is not.
    pub const fn new() -> Self {
        Self::with_net_ok(!bsp::board::info::HAS_NET)
    }

    /// Creates a new `Data` instance with WiFi and MoQ up or down.
    const fn with_net_ok(net_ok: bool) -> Self {
        Data {
            hardware_ok: true,
            software_ok: true,
            wifi_ok: net_ok,
            moq_ok: net_ok,
            ai_ok: true,
            battery_low: false,
            charging: false,
            ptt_on: false,
            ai_on: false,
            have_message: false,
            led_color: None,
            clock: Clock::new(),
            shown: (None, None),
        }
    }

    /// Updates the status from a message.
    fn update(&mut self, msg: &Msg) {
        match msg {
            Msg::PttButton(pressed) => self.ptt_on = *pressed,
            Msg::AiButton(pressed) => self.ai_on = *pressed,
            Msg::BatteryLevel { percent } => self.battery_low = *percent < BATTERY_LOW_PERCENT,
            Msg::UsbConnected(connected) => self.charging = *connected,
            Msg::WifiStatus(connected) => self.wifi_ok = *connected,
            Msg::MoqRelayStatus(ready) => self.moq_ok = *ready,
            Msg::TxtMsgIn { .. } => self.have_message = true,
            Msg::Keyboard { key } => {
                // any key press means the user has seen the message
                self.have_message = false;

                // TODO For testing the LED, until something reports the real status
                if false {
                    match key {
                        'w' => self.wifi_ok = !self.wifi_ok,
                        'a' => self.ai_ok = !self.ai_ok,
                        'm' => self.moq_ok = !self.moq_ok,
                        'h' => self.hardware_ok = !self.hardware_ok,
                        's' => self.software_ok = !self.software_ok,
                        'c' => self.charging = !self.charging,
                        'b' => self.battery_low = !self.battery_low,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Returns the error to show if the network is not available. MoQ needs WiFi, so
    /// only WiFi is reported when that is down.
    fn net_error(&self) -> Option<&'static [u8]> {
        if !self.wifi_ok {
            Some(b"No WiFi")
        } else if !self.moq_ok {
            Some(b"No MoQ")
        } else {
            None
        }
    }

    /// Moves the clock on to `now`. Returns the text for the status row if what is on the
    /// display is not right any more, which is once a second and when the network error
    /// changes.
    fn new_status_text(&mut self, now: MicroSeconds) -> Option<Vec<u8, 160>> {
        self.clock.update(now);
        let shown = (self.clock.unix_seconds(), self.net_error());
        if shown == self.shown {
            return None;
        }
        self.shown = shown;

        let (seconds, error) = shown;
        let mut text = Vec::new(0);
        if let Some(seconds) = seconds {
            for byte in utc_time_of_day(seconds) {
                text.push(byte);
            }
        }
        if let Some(error) = error {
            if !text.is_empty() {
                text.push(b' ');
                text.push(b' ');
            }
            for byte in error {
                text.push(*byte);
            }
        }
        Some(text)
    }

    /// Returns the LED color for the current status, most important first.
    ///
    /// `blink_on` is whether a blinking LED is in the on part of its blink. It
    /// only matters for the colors that blink:
    ///
    /// * hardware error: red
    /// * WiFi error: purple
    /// * unread message: blue, alternating with yellow if charging or the battery
    ///   is low
    /// * battery low and not charging: yellow
    ///
    /// All other colors are solid.
    fn color(&self, blink_on: bool) -> Color {
        if !self.hardware_ok {
            if blink_on { Color::Red } else { Color::Black }
        } else if !self.software_ok {
            Color::Red
        } else if !self.wifi_ok {
            if blink_on {
                Color::Purple
            } else {
                Color::Black
            }
        } else if !self.moq_ok {
            Color::Purple
        } else if self.ptt_on {
            Color::Green
        } else if self.ai_on {
            if !self.ai_ok {
                Color::Purple
            } else {
                Color::Green
            }
        } else if self.have_message {
            if self.charging {
                if blink_on { Color::Blue } else { Color::Yellow }
            } else if self.battery_low {
                if blink_on { Color::Blue } else { Color::Yellow }
            } else {
                if blink_on { Color::Blue } else { Color::Black }
            }
        } else if self.charging {
            Color::Yellow
        } else if self.battery_low {
            if blink_on {
                Color::Yellow
            } else {
                Color::Black
            }
        } else {
            Color::Blue
        }
    }
}

/// The time of day in UTC, like `16:05:09 UTC`, for a time in seconds since 1970.
fn utc_time_of_day(unix_seconds: u64) -> [u8; 12] {
    let seconds = unix_seconds % (24 * 60 * 60);
    let mut text = *b"00:00:00 UTC";
    for (start, value) in [
        (0, seconds / 3600),
        (3, seconds / 60 % 60),
        (6, seconds % 60),
    ] {
        text[start] += (value / 10) as u8;
        text[start + 1] += (value % 10) as u8;
    }
    text
}

/// Handles a message from the dispatcher. The LED and the status row of the display are
/// updated the next time the task runs.
pub fn recv(
    msg: &Msg,
    _sender: &mut crate::mpsc::Sender<Msg>,
    _bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    task_data.status.update(msg);

    if let Msg::CurrentTime { unix_ms } = msg {
        task_data.status.clock.set(*unix_ms, timer::current_time());
    }
}

impl Task for StatusTask {
    /// Method to execute the status task.
    /// Sets the LED if the color for the current status has changed, and prints the status
    /// row if the time or the network error has changed.
    fn run(
        &self,
        sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        let data = &mut task_data.status;

        let now = timer::current_time();
        if let Some(text) = data.new_status_text(now) {
            sender.send(Msg::PrintStatusMsg { text });
        }

        let color = data.color((now.as_u64() / BLINK_HALF_PERIOD_US) % 2 == 0);
        if data.led_color != Some(color) {
            led::set(color);
            data.led_color = Some(color);
        }
    }

    /// Returns the information about the status task.
    fn info(&self) -> &'static TaskInfo {
        &STATUS_TASK_INFO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new() {
        // only a board with a NET CPU has to wait to hear from it
        let data = Data::new();
        assert_eq!(data.wifi_ok, !bsp::board::info::HAS_NET);
        assert_eq!(data.moq_ok, !bsp::board::info::HAS_NET);
    }

    #[test]
    fn test_utc_time_of_day() {
        assert_eq!(&utc_time_of_day(0), b"00:00:00 UTC");
        assert_eq!(&utc_time_of_day(86_399), b"23:59:59 UTC");
        assert_eq!(&utc_time_of_day(86_400), b"00:00:00 UTC");
        // 2024-05-15 16:05:09 UTC
        assert_eq!(&utc_time_of_day(1_715_789_109), b"16:05:09 UTC");
        // the largest value must not panic
        assert_eq!(&utc_time_of_day(u64::MAX)[8..], b" UTC");
    }

    #[test]
    fn test_time_ticks() {
        // the hardware timer wraps around 1.5 seconds after the time arrives
        const HOUR_US: u64 = 3_600_000_000;
        const START_US: u64 = HOUR_US - 1_500_000;
        let mut data = Data::with_net_ok(true);
        // what is printed, a time in ms after the start
        let time_text = |data: &mut Data, ms: u64| {
            data.new_status_text(MicroSeconds((START_US + ms * 1000) % HOUR_US))
                .map(|text| <[u8; 12]>::try_from(&text.data[..text.len()]).unwrap())
        };

        // nothing is shown until there is a time
        assert_eq!(time_text(&mut data, 0), None);
        data.clock.set(1_715_789_109_700, MicroSeconds(START_US)); // 16:05:09.7

        for (ms, text) in [
            (0, Some(b"16:05:09 UTC")),
            (100, None),
            (299, None),
            (300, Some(b"16:05:10 UTC")),
            (400, None),
            (1300, Some(b"16:05:11 UTC")),
            (1600, None), // the timer wrapped around
            (2300, Some(b"16:05:12 UTC")),
            (50_299, Some(b"16:05:59 UTC")), // skips seconds if it did not run
            (50_300, Some(b"16:06:00 UTC")),
        ] {
            assert_eq!(time_text(&mut data, ms), text.copied(), "at {ms} ms");
        }

        // NET corrects the time
        let now = MicroSeconds((START_US + 50_400_000) % HOUR_US);
        data.clock.set(1_715_789_175_000, now);
        assert_eq!(time_text(&mut data, 50_400), Some(*b"16:06:15 UTC"));
        assert!(data.new_status_text(now).is_none());
    }

    #[test]
    fn test_net_error_text() {
        // what is printed, or `None` if the display does not change
        fn check(data: &mut Data, expected: Option<&[u8]>) {
            let text = data.new_status_text(MicroSeconds(0));
            assert_eq!(text.as_ref().map(|t| &t.data[..t.len()]), expected);
        }
        let mut data = Data::with_net_ok(false);

        // before there is a time, only the error is shown
        check(&mut data, Some(b"No WiFi"));
        check(&mut data, None);

        data.clock.set(1_715_789_109_000, MicroSeconds(0)); // 16:05:09
        check(&mut data, Some(b"16:05:09 UTC  No WiFi"));

        // a change is shown without waiting for the next second
        data.update(&Msg::WifiStatus(true));
        check(&mut data, Some(b"16:05:09 UTC  No MoQ"));
        data.update(&Msg::MoqRelayStatus(true));
        check(&mut data, Some(b"16:05:09 UTC"));
        check(&mut data, None);
        data.update(&Msg::WifiStatus(false));
        check(&mut data, Some(b"16:05:09 UTC  No WiFi"));
    }

    #[test]
    fn test_net_error_cleared_without_time() {
        let mut data = Data::with_net_ok(false);
        assert!(data.new_status_text(MicroSeconds(0)).is_some());

        data.update(&Msg::WifiStatus(true));
        data.update(&Msg::MoqRelayStatus(true));
        let text = data.new_status_text(MicroSeconds(0));
        assert!(text.is_some_and(|text| text.is_empty()));
    }

    #[test]
    fn test_print_time() {
        use crate::channel::mpsc;
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        hal::init(0); // the simulated LED does not work before this

        // nothing is printed before the time arrives
        StatusTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        assert!(receiver.recv() == Msg::None);

        recv(
            &Msg::CurrentTime {
                unix_ms: 1_715_789_109_123,
            },
            &mut sender,
            &mut bsp,
            &mut task_data,
            &mut metrics,
        );
        assert!(receiver.recv() == Msg::None);
        StatusTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        let Msg::PrintStatusMsg { text } = receiver.recv() else {
            panic!("nothing printed");
        };
        assert_eq!(&text.data[..text.len()], b"16:05:09 UTC");
        assert!(receiver.recv() == Msg::None);

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_starts_disconnected() {
        // how a board with a NET CPU starts
        let mut data = Data::with_net_ok(false);
        assert!(data.color(true) == Color::Purple);
        assert!(data.color(false) == Color::Black);

        data.update(&Msg::WifiStatus(true));
        assert!(data.color(false) == Color::Purple);

        data.update(&Msg::MoqRelayStatus(true));
        assert!(data.color(true) == Color::Blue);
    }

    #[test]
    fn test_buttons() {
        let mut data = Data::with_net_ok(true);
        assert!(data.color(true) == Color::Blue);

        data.update(&Msg::PttButton(true));
        assert!(data.ptt_on && !data.ai_on);
        assert!(data.color(true) == Color::Green);

        data.update(&Msg::AiButton(true));
        data.update(&Msg::PttButton(false));
        assert!(!data.ptt_on && data.ai_on);
        assert!(data.color(true) == Color::Green);

        data.update(&Msg::AiButton(false));
        assert!(data.color(true) == Color::Blue);
    }

    #[test]
    fn test_net_status() {
        let mut data = Data::with_net_ok(true);
        data.update(&Msg::MoqRelayStatus(false));
        assert!(data.color(true) == Color::Purple);
        data.update(&Msg::WifiStatus(false));
        assert!(data.color(false) == Color::Black);

        data.update(&Msg::WifiStatus(true));
        data.update(&Msg::MoqRelayStatus(true));
        assert!(data.color(true) == Color::Blue);
    }

    #[test]
    fn test_text_message() {
        let mut data = Data::with_net_ok(true);
        data.update(&Msg::TxtMsgIn {
            object_id: 0,
            group_id: 0,
            track_alias: 0,
            text: nstd::vec::Vec::new(0),
        });
        assert!(data.have_message);

        // buttons do not clear it, but any key does
        data.update(&Msg::PttButton(true));
        data.update(&Msg::PttButton(false));
        assert!(data.have_message);
        for key in ['x', 'w', '\r'] {
            data.have_message = true;
            data.update(&Msg::Keyboard { key });
            assert!(!data.have_message);
        }
    }

    #[test]
    fn test_status_colors() {
        // the color in the on part, and in the off part, of a blink
        fn colors(set: fn(&mut Data)) -> (Color, Color) {
            let mut data = Data::with_net_ok(true);
            set(&mut data);
            (data.color(true), data.color(false))
        }

        assert!(colors(|_| {}) == (Color::Blue, Color::Blue));
        assert!(colors(|d| d.hardware_ok = false) == (Color::Red, Color::Black));
        assert!(colors(|d| d.software_ok = false) == (Color::Red, Color::Red));
        assert!(colors(|d| d.wifi_ok = false) == (Color::Purple, Color::Black));
        assert!(colors(|d| d.moq_ok = false) == (Color::Purple, Color::Purple));
        assert!(colors(|d| d.charging = true) == (Color::Yellow, Color::Yellow));
        assert!(colors(|d| d.battery_low = true) == (Color::Yellow, Color::Black));
    }

    #[test]
    fn test_typing_does_not_change_status() {
        let mut data = Data::with_net_ok(true);
        for key in ['w', 'a', 'm', 'h', 's', 'c', 'b'] {
            data.update(&Msg::Keyboard { key });
            assert!(data.color(true) == Color::Blue);
            assert!(data.color(false) == Color::Blue);
            assert!(data.ai_ok);
        }
    }

    #[test]
    fn test_ai_not_working() {
        let mut data = Data::with_net_ok(true);
        data.ai_ok = false;
        assert!(data.color(true) == Color::Blue);

        data.update(&Msg::AiButton(true));
        assert!(data.color(true) == Color::Purple);

        data.update(&Msg::AiButton(false));
        assert!(data.color(true) == Color::Blue);
    }
}
