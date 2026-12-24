//! # LED Module
//!
//! This module provides functionality for controlling the LED on the board.
//! It includes methods for initializing the LED and setting its colors.
//!
//! ## Enums
//!
//! - `Color`: An enumeration of possible LED colors (Black, White, Red, Green, Blue).
//!
//! ## Functions
//!
//! - `set`: Sets the color of the LEDs based on the provided `Color` enum value.
//!
//! ## Example
//!
//! ```rust
//!  use bsp::BSP;
//!  use bsp::led;
//!  let mut bsp = BSP::new();
//!  bsp.init();
//!
//!  led::set(led::Color::Blue);
//!  led::set(led::Color::Black); // turn off LED
//! ```
//!

extern crate hal;

use crate::board;

#[cfg(feature = "std")]
extern crate std;

pub struct Led {}

impl Led {
    #[inline(never)]
    pub fn new() -> Self {
        Led {}
    }

    #[inline(never)]
    pub fn init(&self) {
        board::info::LED_RED_PIN.output_push_pull();
        board::info::LED_GREEN_PIN.output_push_pull();
        board::info::LED_BLUE_PIN.output_push_pull();

        set(Color::Black);
    }
}

// Color Design Info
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

/// Represents the possible colors for the LED.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Color {
    Black,
    Red, // only used for errors
    Blue,
    Yellow,
    Purple,
    Orange,
    // Avoid following colors due to users with color blindness
    Green,
    // Only use following for development debugging
    Teal,
    White,
}

/// Sets the color of the LED based on the provided `Color` enum value.
pub fn set(c: Color) {
    let (mut r, mut g, mut b) = match c {
        Color::Black => (0, 0, 0),
        Color::White => (255, 255, 255),
        Color::Red => (255, 0, 0),
        Color::Green => (0, 255, 0),
        Color::Blue => (0, 0, 255),
        Color::Teal => (0, 255, 255),
        Color::Yellow => (255, 255, 0),
        Color::Purple => (255, 0, 255),
        Color::Orange => (255, 165, 0),
    };

    let invert_leds = board::info::LEDS_INVERTED;
    if invert_leds {
        r = 255 - r;
        g = 255 - g;
        b = 255 - b;
    }

    if r > 128 {
        board::info::LED_RED_PIN.high();
    } else {
        board::info::LED_RED_PIN.low();
    }
    if g > 128 {
        board::info::LED_GREEN_PIN.high();
    } else {
        board::info::LED_GREEN_PIN.low();
    }
    if b > 128 {
        board::info::LED_BLUE_PIN.high();
    } else {
        board::info::LED_BLUE_PIN.low();
    }

    #[cfg(feature = "std")]
    std::print!("LED: {},{},{}\r\n", r, g, b);
}
