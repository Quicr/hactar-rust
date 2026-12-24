//! The `status_task` module contains the implementation of the status task.
//!
//! This task tracks the status of the device and sets the LED to show it.

use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use bsp::led::{self, Color};

/// Structure representing the status task.
pub struct StatusTask {}

/// The battery is low when its charge is less than this percentage.
const BATTERY_LOW_PERCENT: u8 = 20;

/// How long the LED is on, and then off, when it blinks, in microseconds.
const BLINK_HALF_PERIOD_US: u64 = 500_000;

/// Information about the status task.
const STATUS_TASK_INFO: TaskInfo = TaskInfo {
    name: b"Status__",
    run_every_us: 100_000,
    time_budget_us: 1_000,
    mem_budget_bytes: 500,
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
}

impl Data {
    /// Creates a new `Data` instance. Everything is assumed to be OK until
    /// something reports that it is not.
    pub const fn new() -> Self {
        Data {
            hardware_ok: true,
            software_ok: true,
            wifi_ok: true,
            moq_ok: true,
            ai_ok: true,
            battery_low: false,
            charging: false,
            ptt_on: false,
            ai_on: false,
            have_message: false,
            led_color: None,
        }
    }

    /// Updates the status from a message.
    fn update(&mut self, msg: &Msg) {
        match msg {
            Msg::PttButton(pressed) => self.ptt_on = *pressed,
            Msg::AiButton(pressed) => self.ai_on = *pressed,
            Msg::BatteryLevel { percent } => self.battery_low = *percent < BATTERY_LOW_PERCENT,
            Msg::TxtMsgIn { .. } => self.have_message = true,
            Msg::Keyboard { key } => {
                // any key press means the user has seen the message
                self.have_message = false;

                // For testing the LED, until something reports the real status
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
            _ => {}
        }
    }

    /// Returns the LED color for the current status, most important first.
    ///
    /// `blink_on` is whether a blinking LED is in the on part of its blink. It
    /// only matters when charging or when there is an unread message, the other
    /// colors are solid.
    fn color(&self, blink_on: bool) -> Color {
        if !self.hardware_ok || !self.software_ok {
            Color::Red
        } else if !self.moq_ok || !self.wifi_ok {
            Color::Orange
        } else if !self.ai_ok {
            Color::Purple
        } else if self.charging {
            if blink_on { Color::Yellow } else { Color::Black }
        } else if self.battery_low {
            Color::Yellow
        } else if self.ptt_on || self.ai_on {
            Color::Green
        } else if self.have_message {
            if blink_on { Color::Blue } else { Color::Black }
        } else {
            Color::Blue
        }
    }
}

/// Handles a message from the dispatcher. The LED is updated the next time the
/// task runs.
pub fn recv(
    msg: &Msg,
    _sender: &mut crate::mpsc::Sender<Msg>,
    _bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    task_data.status.update(msg);
}

impl Task for StatusTask {
    /// Method to execute the status task.
    /// Sets the LED if the color for the current status has changed.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        let data = &mut task_data.status;

        let now = hal::timer::current_time().as_u64();
        let color = data.color((now / BLINK_HALF_PERIOD_US) % 2 == 0);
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
    fn test_buttons() {
        let mut data = Data::new();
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
    fn test_battery_level() {
        let mut data = Data::new();
        for (percent, low) in [(0, true), (19, true), (20, false), (100, false)] {
            data.update(&Msg::BatteryLevel { percent });
            assert_eq!(data.battery_low, low, "{} percent", percent);
        }
    }

    #[test]
    fn test_text_message() {
        let mut data = Data::new();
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
    fn test_toggle_keys() {
        let mut data = Data::new();
        for (key, color) in [
            ('w', Color::Orange),
            ('m', Color::Orange),
            ('a', Color::Purple),
        ] {
            data.update(&Msg::Keyboard { key });
            assert_eq!(data.wifi_ok, key != 'w');
            assert_eq!(data.moq_ok, key != 'm');
            assert_eq!(data.ai_ok, key != 'a');
            assert!(data.color(true) == color);

            data.update(&Msg::Keyboard { key });
            assert!(data.wifi_ok && data.moq_ok && data.ai_ok);
            assert!(data.color(true) == Color::Blue);
        }
    }

    #[test]
    fn test_color_priority() {
        // Start with everything set, then clear from most to least important.
        let mut data = Data {
            hardware_ok: false,
            software_ok: false,
            wifi_ok: false,
            moq_ok: false,
            ai_ok: false,
            battery_low: true,
            charging: true,
            ptt_on: true,
            ai_on: true,
            have_message: true,
            led_color: None,
        };
        assert!(data.color(true) == Color::Red);
        data.hardware_ok = true;
        assert!(data.color(true) == Color::Red);
        data.software_ok = true;
        assert!(data.color(true) == Color::Orange);
        data.moq_ok = true;
        assert!(data.color(true) == Color::Orange);
        data.wifi_ok = true;
        assert!(data.color(true) == Color::Purple);
        data.ai_ok = true;
        assert!(data.color(true) == Color::Yellow);
        data.battery_low = false;
        assert!(data.color(true) == Color::Yellow);
        data.charging = false;
        assert!(data.color(true) == Color::Green);
        data.ptt_on = false;
        assert!(data.color(true) == Color::Green);
        data.ai_on = false;
        assert!(data.color(true) == Color::Blue);
        data.have_message = false;
        assert!(data.color(true) == Color::Blue);
    }

    #[test]
    fn test_blinking() {
        let mut data = Data::new();
        assert!(data.color(false) == Color::Blue);

        data.have_message = true;
        assert!(data.color(true) == Color::Blue);
        assert!(data.color(false) == Color::Black);

        // charging blinks yellow, whether or not the battery is low
        for low in [false, true] {
            data.charging = true;
            data.battery_low = low;
            assert!(data.color(true) == Color::Yellow);
            assert!(data.color(false) == Color::Black);
        }
        data.charging = false;
        data.battery_low = false;

        // anything more important is solid, even with an unread message
        data.ptt_on = true;
        assert!(data.color(false) == Color::Green);
        data.battery_low = true;
        assert!(data.color(false) == Color::Yellow);
        data.ai_ok = false;
        assert!(data.color(false) == Color::Purple);
        data.wifi_ok = false;
        assert!(data.color(false) == Color::Orange);
        data.hardware_ok = false;
        assert!(data.color(false) == Color::Red);
    }
}
