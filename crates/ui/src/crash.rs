//! Reports a panic or a CPU fault to the MGMT CPU, as a log message.
//!
//! The normal log can not be used for this, as it needs the USART1 interrupt to send the
//! bytes. See "Panics and Faults" in Architecture.md.

// The simulator does not use this, but its tests do.
#![cfg_attr(feature = "std", allow(dead_code))]

use core::fmt;

/// The longest report. The rest is cut off, and the text then ends in `...`.
const MAX_REPORT: usize = 256;

/// Fixed size text that only holds printable ASCII, as `ctl` does not show a log message
/// that is not valid UTF-8. Nothing in here may panic.
struct Report {
    buf: [u8; MAX_REPORT],
    len: usize,
}

impl Report {
    const ELLIPSIS: &'static [u8] = b"...";

    const fn new() -> Self {
        Report {
            buf: [0; MAX_REPORT],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        self.buf.get(..self.len).unwrap_or(&[])
    }
}

impl fmt::Write for Report {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            let Some(slot) = self.buf.get_mut(self.len) else {
                let end = self.buf.iter_mut().rev();
                for (slot, dot) in end.zip(Self::ELLIPSIS) {
                    *slot = *dot;
                }
                return Err(fmt::Error); // full, so stop formatting
            };
            *slot = match c {
                ' '..='~' => c as u8,
                '\n' | '\r' | '\t' => b' ', // keep it on one line
                _ => b'?',
            };
            self.len += 1;
        }
        Ok(())
    }
}

/// Turns off interrupts, turns the LED red and sends the text to the MGMT CPU. Returns
/// once it has been sent, or if it can not be sent. Never turns interrupts on again.
///
/// Does nothing if called again, which happens if this itself panics or faults.
#[cfg(not(feature = "std"))]
pub fn report(text: fmt::Arguments) {
    use core::ptr::addr_of_mut;
    use core::sync::atomic::{AtomicBool, Ordering};

    static STARTED: AtomicBool = AtomicBool::new(false);
    // static, as there may be little stack left
    static mut REPORT: Report = Report::new();

    // Do first, so that no interrupt handler can panic and stop this report
    hal::cpu::disable_interrupts();

    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    bsp::led::set(bsp::led::Color::Red);

    // SAFETY: STARTED makes sure that this is only reached once
    let report = unsafe { &mut *addr_of_mut!(REPORT) };
    // an error only means that the text was cut off
    let _ = fmt::write(report, text);
    bsp::console::panic_print(report.as_bytes());
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::String;

    fn text(args: fmt::Arguments) -> String {
        let mut report = Report::new();
        let _ = fmt::write(&mut report, args);
        String::from_utf8(report.as_bytes().to_vec()).unwrap()
    }

    #[test]
    fn test_report_text() {
        assert_eq!(text(format_args!("")), "");
        assert_eq!(
            text(format_args!("PANIC {}:{}: {}", "a.rs", 12, "E1")),
            "PANIC a.rs:12: E1"
        );
        assert_eq!(text(format_args!("a\nb\u{e9}c\0")), "a b?c?");
    }

    #[test]
    fn test_report_is_cut_off() {
        let fits = "x".repeat(MAX_REPORT);
        assert_eq!(text(format_args!("{fits}")), fits);

        let cut = std::format!("{}...", "x".repeat(MAX_REPORT - 3));
        assert_eq!(text(format_args!("{fits}y")), cut);
        assert_eq!(text(format_args!("{fits}{}{fits}", 1)), cut);
    }
}
