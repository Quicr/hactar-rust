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

/// The most addresses in a backtrace
const MAX_DEPTH: usize = 24;

/// How many addresses are in each line of the log
const ADDRESSES_PER_LINE: usize = 12;

/// Logs the addresses of the code that called this, with the innermost first. Only use
/// this after `begin`.
///
/// This is inlined so that it starts from the frame of the panic or fault handler.
#[cfg(target_arch = "arm")]
#[inline(always)]
pub fn backtrace() {
    let frame: u32;
    // SAFETY: this only reads r7, which is the frame pointer in Thumb code
    unsafe {
        core::arch::asm!("mov {}, r7", out(reg) frame, options(nomem, nostack, preserves_flags));
    }
    log_backtrace(frame);
}

#[cfg(target_arch = "arm")]
#[inline(never)]
fn log_backtrace(frame: u32) {
    unsafe extern "C" {
        static _heap_start: u8;
        static _estack: u8;
    }
    let stack = &raw const _heap_start as u32..&raw const _estack as u32;
    // SAFETY: `walk` only reads aligned words in the stack
    let read = |address: u32| unsafe { core::ptr::read_volatile(address as *const u32) };

    let mut line = [b' '; ADDRESSES_PER_LINE * 9]; // 8 digits and a space for each
    let mut len = 0;
    walk(frame, stack, read, |address| {
        if let Some(out) = line.get_mut(len..len + 8) {
            out.copy_from_slice(&hex(address));
            len += 9;
        }
        if len >= line.len() {
            nstd::error!("BT {}", &line[..]);
            len = 0;
        }
    });
    if len > 0 {
        nstd::error!("BT {}", line.get(..len).unwrap_or(&[]));
    }
}

/// Follows the frame pointers up the stack, and calls `found` with each code address.
///
/// Each function saves the frame pointer of its caller and then its return address next to
/// each other, and its own frame pointer is the address of those. An interrupt or fault
/// handler has a special return address. The CPU has then saved 8 registers just after it,
/// and the one at index 6 is the address of the instruction that was interrupted.
///
/// A return address is just after the call, and is odd as that means Thumb code. 2 is
/// subtracted from it, so that looking it up gives the line of the call.
///
/// The stack may be damaged, so this only reads from `stack`, and stops at anything that
/// does not look right.
fn walk(
    mut frame: u32,
    stack: core::ops::Range<u32>,
    read: impl Fn(u32) -> u32,
    mut found: impl FnMut(u32),
) {
    const FLASH: core::ops::Range<u32> = 0x0800_0000..0x0810_0000;
    const EXCEPTION_RETURN: u32 = 0xFFFF_FFE0; // and above

    let read = |address: u32| {
        let valid = address % 4 == 0 && stack.contains(&address);
        valid.then(|| read(address))
    };
    for _ in 0..MAX_DEPTH {
        let (Some(caller), Some(mut address)) = (read(frame), read(frame.wrapping_add(4))) else {
            return;
        };
        // Reset_Handler has no caller, and its return address is the reset value of lr
        if address >= EXCEPTION_RETURN && address != u32::MAX {
            let Some(interrupted) = read(frame.wrapping_add(8 + 6 * 4)) else {
                return;
            };
            address = interrupted;
        }
        if !FLASH.contains(&address) {
            return;
        }
        let is_return = address % 2 == 1;
        found(if is_return { address - 2 } else { address });
        // the stack grows down, so this can not loop
        if caller <= frame {
            return;
        }
        frame = caller;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    const STACK: u32 = 0x2000_0000;

    /// The addresses found in a stack with these words, from the frame at index `first`
    fn addresses(words: &[u32], first: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let end = STACK + 4 * words.len() as u32;
        let read = |address: u32| words[(address - STACK) as usize / 4];
        walk(STACK + 4 * first, STACK..end, read, |a| out.push(a));
        out
    }

    #[test]
    fn test_walk() {
        let words = [
            7,
            STACK + 16,
            0x0800_0101,
            7,
            STACK + 24,
            0x0800_0201,
            0,
            u32::MAX,
        ];
        assert_eq!(addresses(&words, 1), [0x0800_00FF, 0x0800_01FF]);
    }

    #[test]
    fn test_walk_interrupt() {
        // the 8 registers that the CPU saves are r0 to r3, r12, lr, pc and xpsr
        let mut words = [0; 12];
        words[..2].copy_from_slice(&[STACK + 40, 0xFFFF_FFF9]);
        words[7] = 0x0800_0301; // lr
        words[8] = 0x0800_0400; // pc
        words[10..].copy_from_slice(&[0, 0x0800_0501]);
        assert_eq!(addresses(&words, 0), [0x0800_0400, 0x0800_04FF]);
        // the saved registers do not fit in the stack
        assert_eq!(addresses(&words[..5], 0), []);
    }

    #[test]
    fn test_walk_damaged_stack() {
        let code = 0x0800_0101;
        let call = code - 2;
        assert_eq!(addresses(&[STACK, code], 0), [call]); // loop
        assert_eq!(addresses(&[STACK + 2, code], 0), [call]); // not aligned
        assert_eq!(addresses(&[u32::MAX - 3, code], 0), [call]); // past the end
        assert_eq!(addresses(&[STACK + 4, code], 0), [call]); // no space for 2 words
        assert_eq!(addresses(&[STACK + 8, 0x1234_5678, 0, code], 0), []); // not code
        assert_eq!(addresses(&[0, code], 9), []); // starts outside

        let deep: Vec<u32> = (0..100).flat_map(|i| [STACK + 8 * (i + 1), code]).collect();
        assert_eq!(addresses(&deep, 0).len(), MAX_DEPTH);
    }

    #[test]
    fn test_hex() {
        assert_eq!(hex(0), *b"00000000");
        assert_eq!(hex(0x0129_abcf), *b"0129abcf");
        assert_eq!(hex(u32::MAX), *b"ffffffff");
    }
}
