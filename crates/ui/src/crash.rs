//! Gets the log ready to report a panic or a CPU fault to the MGMT CPU.
//!
//! The normal log can not be used for this, as it needs the USART1 interrupt to send the
//! bytes. See "Panics and Faults" in Architecture.md.
//!
//! This does not use `core::fmt`, to save flash.

// The simulator does not use this, but its tests do.
#![cfg_attr(feature = "std", allow(dead_code))]

/// Turns off interrupts, turns the LED red and makes the log work without interrupts.
/// After this, `error!` only returns once the line has been sent, or if it can not be
/// sent. Never turns interrupts on again.
///
/// Returns false if it was called before, which happens if the code that reports a panic
/// itself panics or faults. Do not log anything then.
#[cfg(not(feature = "std"))]
pub fn begin() -> bool {
    use core::sync::atomic::{AtomicBool, Ordering};
    use nstd::log::{self, Level};

    static STARTED: AtomicBool = AtomicBool::new(false);

    // Do first, so that no interrupt handler can panic and stop this report
    hal::cpu::disable_interrupts();

    if STARTED.swap(true, Ordering::Relaxed) {
        return false;
    }
    bsp::led::set(bsp::led::Color::Red);
    log::init(|_, line| bsp::console::panic_print(line), Level::Error);
    true
}

/// The 8 hex digits of `v`, as the log can only print numbers in decimal.
pub fn hex(v: u32) -> [u8; 8] {
    let mut rest = v;
    [(); 8].map(|_| {
        let digit = (rest >> 28) as u8;
        rest <<= 4;
        match digit {
            0..=9 => b'0' + digit,
            _ => b'a' + (digit - 10),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex() {
        assert_eq!(hex(0), *b"00000000");
        assert_eq!(hex(0x0129_abcf), *b"0129abcf");
        assert_eq!(hex(u32::MAX), *b"ffffffff");
    }
}
