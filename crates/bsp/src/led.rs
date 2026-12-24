//! # LED Module
//!
//! This module provides functionality for controlling the LED on the board.
//! It includes methods for initializing the LED and setting its colors.
//!
//! ## Enums
//!
//! - `Color`: An enumeration of named LED colors.
//!
//! ## Functions
//!
//! - `set`: Sets the color of the LEDs based on the provided `Color` enum value.
//! - `set_rgb`: Sets the LED to any color.
//!
//! The LED is driven by PWM on boards with `HAS_LED_PWM`. On other boards the
//! red, green, and blue parts can only be on or off.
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
//!  led::set_rgb(255, 40, 0);
//!  led::set(led::Color::Black); // turn off LED
//! ```
//!

extern crate hal;

use crate::board;
use hal::gpio::Pin;
use hal::pwm;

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
        if board::info::HAS_LED_PWM {
            // start the timer before connecting the pins, so the LED stays off
            pwm::init3(board::info::LEDS_INVERTED);

            board::info::LED_RED_PIN.alt_fun(pwm::TIM3_AF, false);
            board::info::LED_GREEN_PIN.alt_fun(pwm::TIM3_AF, false);
            board::info::LED_BLUE_PIN.alt_fun(pwm::TIM3_AF, false);
        } else {
            board::info::LED_RED_PIN.output_push_pull();
            board::info::LED_GREEN_PIN.output_push_pull();
            board::info::LED_BLUE_PIN.output_push_pull();
        }

        set(Color::Black);
    }
}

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
    let (r, g, b) = match c {
        Color::Black => (0, 0, 0),
        Color::White => (255, 255, 255),
        Color::Red => (255, 0, 0),
        Color::Green => (0, 255, 0),
        Color::Blue => (0, 0, 255),
        Color::Teal => (0, 255, 255),
        Color::Yellow => (180, 255, 0), // toward green, to stand out from orange
        Color::Purple => (255, 0, 255),
        Color::Orange => (255, 64, 0), // toward red, to stand out from yellow
    };

    set_rgb(r, g, b);
}

/// On boards without PWM for the LED, a part of the color above this is on.
const ON_THRESHOLD: u8 = 32;

/// Sets the LED to any color, with each part from 0 (off) to 255 (fully on).
///
/// On boards without PWM for the LED, each part is on if it is above 32 and
/// off otherwise. This makes orange look yellow, and not red, which is for errors.
pub fn set_rgb(r: u8, g: u8, b: u8) {
    if board::info::HAS_LED_PWM {
        pwm::set3(r, g, b);
    } else {
        set_pin(board::info::LED_RED_PIN, r > ON_THRESHOLD);
        set_pin(board::info::LED_GREEN_PIN, g > ON_THRESHOLD);
        set_pin(board::info::LED_BLUE_PIN, b > ON_THRESHOLD);
    }

    #[cfg(feature = "std")]
    std::print!("LED: {},{},{}\r\n", r, g, b);
}

/// Turns one part of the LED on or off, on boards without PWM for the LED.
fn set_pin(pin: Pin, on: bool) {
    if on != board::info::LEDS_INVERTED {
        pin.high();
    } else {
        pin.low();
    }
}
