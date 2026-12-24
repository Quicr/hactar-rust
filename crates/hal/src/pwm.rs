//! # PWM Module
//!
//! This module generates Pulse Width Modulation (PWM) signals with TIM3. Once
//! started, the timer runs without the CPU or any interrupts.
//!
//! ## Functions
//!
//! - `init3`: Starts PWM on TIM3 channels 1 to 3, with all of them off.
//! - `set3`: Sets the duty of TIM3 channels 1 to 3.
//!
//! The pins must be handed to the timer separately, with `Pin::alt_fun`. Do that
//! after `init3`, so that the outputs are already off when the pins switch over.

use core::ptr;

use super::cpu;
use super::cpu::*;

use super::cpu::TIM_GEN as TIM3;

/// Alternate function number that connects pins to TIM3.
pub const TIM3_AF: u8 = 2;

/// TIM3 is on APB1 so its clock is 84 MHz. The PWM frequency is
/// 84 MHz / 66 / 255, which is about 5 kHz.
const PRESCALER: u32 = 66;

/// Timer counts in one PWM period. With 255 counts, a duty of 0 is always off and
/// a duty of 255 is always on.
const PERIOD: u32 = 255;

/// Output compare mode "PWM mode 1": active while the counter is below the duty.
const PWM_MODE_1: u32 = 0b110;

/// Starts PWM on TIM3 channels 1 to 3, with all of them off.
///
/// Set `active_low` if the outputs are on when the pin is low.
#[inline(never)]
pub fn init3(active_low: bool) {
    // enable TIM3 clock
    cpu::write!(RCC.apb1enr[TIM3EN;1], 1);

    cpu::write!(TIM3.psc, PRESCALER - 1);
    cpu::write!(TIM3.arr, PERIOD - 1);

    // start with everything off
    set3(0, 0, 0);

    // PWM mode, with preload so that a new duty takes effect at the start of a
    // period and does not cause a glitch
    cpu::write!(TIM3.ccmr1[TIM_GEN::ccmr1_output::OC1M;3], PWM_MODE_1);
    cpu::write!(TIM3.ccmr1[TIM_GEN::ccmr1_output::OC1PE;1], 1);
    cpu::write!(TIM3.ccmr1[TIM_GEN::ccmr1_output::OC2M;3], PWM_MODE_1);
    cpu::write!(TIM3.ccmr1[TIM_GEN::ccmr1_output::OC2PE;1], 1);
    cpu::write!(TIM3.ccmr2[TIM_GEN::ccmr2_output::OC3M;3], PWM_MODE_1);
    cpu::write!(TIM3.ccmr2[TIM_GEN::ccmr2_output::OC3PE;1], 1);

    // force load of prescaler, period and duty
    cpu::write!(TIM3.egr[UG;1], 1);

    // set polarity, then enable the outputs
    let polarity = active_low as u32;
    cpu::write!(TIM3.ccer[CC1P;1], polarity);
    cpu::write!(TIM3.ccer[CC2P;1], polarity);
    cpu::write!(TIM3.ccer[CC3P;1], polarity);
    cpu::write!(TIM3.ccer[CC1E;1], 1);
    cpu::write!(TIM3.ccer[CC2E;1], 1);
    cpu::write!(TIM3.ccer[CC3E;1], 1);

    // enable counter
    cpu::write!(TIM3.cr1[CEN;1], 1);
}

/// Sets the duty of TIM3 channels 1 to 3, from 0 (always off) to 255 (always on).
#[inline(never)]
pub fn set3(ch1: u8, ch2: u8, ch3: u8) {
    cpu::write!(TIM3.ccr1, ch1 as u32);
    cpu::write!(TIM3.ccr2, ch2 as u32);
    cpu::write!(TIM3.ccr3, ch3 as u32);
}
