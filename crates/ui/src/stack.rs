//! Stack usage tracking and painting.
//!
//! Startup fills the unused part of the stack with a known value, which is called painting it. The
//! stack grows down, so the lowest address that does not have this value any more shows how much was
//! used. Interrupt handlers use the same stack, so they can add to this at any time.

#[cfg(target_arch = "arm")]
use core::{arch::asm, ptr::addr_of};

#[cfg(target_arch = "arm")]
unsafe extern "C" {
    static _estack: u8;
    static _heap_start: u8;
    static _stack_reserve_start: u8;
    static _stack_reserve_end: u8;
}

#[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
pub const STACK_PAINT_BYTE: u8 = 0xc5; // this is used by startup
#[cfg(any(target_arch = "arm", test))]
const STACK_PAINT: u32 = u32::from_ne_bytes([STACK_PAINT_BYTE; 4]);

/// `lowest_used` stops looking for used stack after this many words that are all still painted.
///
/// A function does not have to write to all of its stack, so there can be painted words above ones
/// that were used. This has to be more than the largest variable on the stack that can stay
/// unwritten. It also sets how long each measurement takes.
#[cfg(any(target_arch = "arm", test))]
const MAX_GAP_WORDS: usize = 1024 / 4;

/// Returns the lowest address below `top` that is not painted any more, or `top` if there is none.
/// This looks down from `top`, until `limit` or until there are `MAX_GAP_WORDS` painted words.
///
/// This is always inlined, as its callers can not have calls that use the stack it looks at.
///
/// # Safety
/// All the words from `limit` to `top` have to be readable.
#[cfg(any(target_arch = "arm", test))]
#[inline(always)]
unsafe fn lowest_used(top: *mut u32, limit: *mut u32) -> *mut u32 {
    let mut lowest = top;
    let mut address = top;
    let mut gap = 0;
    while address > limit && gap < MAX_GAP_WORDS {
        address = address.wrapping_sub(1);
        // SAFETY: the address is from `limit` to `top`
        if unsafe { address.read_volatile() } == STACK_PAINT {
            gap += 1;
        } else {
            lowest = address;
            gap = 0;
        }
    }
    lowest
}

/// Paints the words from `bottom` up to `top`. This is always inlined, and the writes are volatile
/// so that they do not become a call to `memset`, as that would paint over its own stack.
///
/// # Safety
/// All these words have to be writable and not in use.
#[cfg(any(target_arch = "arm", test))]
#[inline(always)]
unsafe fn paint(bottom: *mut u32, top: *mut u32) {
    let mut address = bottom;
    while address < top {
        // SAFETY: the address is from `bottom` to `top`
        unsafe { address.write_volatile(STACK_PAINT) };
        address = address.wrapping_add(1);
    }
}

/// The stack pointer of the function that this is inlined in.
#[cfg(target_arch = "arm")]
#[inline(always)]
fn stack_pointer() -> *mut u32 {
    let sp: *mut u32;
    // SAFETY: this only reads a register
    unsafe { asm!("mov {}, sp", out(reg) sp, options(nomem, nostack, preserves_flags)) };
    sp
}

/// The first whole word after the static variables. The stack must never get to it.
#[cfg(target_arch = "arm")]
#[inline(always)]
fn stack_limit() -> *mut u32 {
    (addr_of!(_heap_start) as usize).next_multiple_of(4) as *mut u32
}

/// The size of the stack that the linker script reserves.
#[cfg(target_arch = "arm")]
#[inline(always)]
fn reserved() -> usize {
    addr_of!(_stack_reserve_end) as usize - addr_of!(_stack_reserve_start) as usize
}

/// Paints the stack below the function that calls this, and returns its stack pointer to pass to
/// `used_below`.
///
/// This and `used_below` are always inlined, so that the stack of the function that calls them is not
/// counted.
#[cfg(target_arch = "arm")]
#[inline(always)]
pub fn repaint() -> usize {
    let top = stack_pointer();
    // SAFETY: this is the part of RAM between the static variables and the stack in use. An
    // interrupt handler can use it in the middle of this, but is done with it when it returns.
    unsafe { paint(lowest_used(top, stack_limit()), top) };
    top as usize
}

/// Returns the most bytes of stack used below `top` since `repaint` returned it.
///
/// A function that is called in between is only counted if it is not inlined.
#[cfg(target_arch = "arm")]
#[inline(always)]
pub fn used_below(top: usize) -> usize {
    // SAFETY: as in `repaint`
    let lowest = unsafe { lowest_used(top as *mut u32, stack_limit()) };
    if addr_of!(_estack) as usize - lowest as usize > reserved() {
        panic!("Stack overflow");
    }
    top - lowest as usize
}

#[cfg(not(target_arch = "arm"))]
pub fn repaint() -> usize {
    0
}

/// This is 0 in the simulator.
#[cfg(not(target_arch = "arm"))]
pub fn used_below(_top: usize) -> usize {
    0
}

/// Returns the most bytes of stack used since startup, and the bytes reserved for the stack. These
/// are 0 in the simulator.
///
/// This looks at all of the painted memory, so it is slow. `repaint` paints again, so after that
/// this only includes what was used since then.
#[cfg(target_arch = "arm")]
#[inline(never)]
pub fn usage() -> (usize, usize) {
    let end = addr_of!(_estack) as usize;
    let mut lowest = stack_limit();
    // SAFETY: this is the part of RAM from the static variables to the end of the stack
    while (lowest as usize) < end && unsafe { lowest.read_volatile() } == STACK_PAINT {
        lowest = lowest.wrapping_add(1);
    }

    let usage = end - lowest as usize;
    if usage > reserved() {
        panic!("Stack overflow");
    }
    (usage, reserved())
}

#[cfg(not(target_arch = "arm"))]
pub fn usage() -> (usize, usize) {
    (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 1000;

    /// The number of words used in a stack of `SIZE` words, where the words at these distances from
    /// the top were written
    fn words_used(written: &[usize]) -> usize {
        let mut stack = [STACK_PAINT; SIZE];
        for distance in written {
            stack[SIZE - distance] = 0;
        }
        let range = stack.as_mut_ptr_range();
        // SAFETY: these are the start and end of the array
        let lowest = unsafe { lowest_used(range.end, range.start) };
        (range.end as usize - lowest as usize) / 4
    }

    #[test]
    fn test_lowest_used() {
        assert_eq!(words_used(&[]), 0);
        assert_eq!(words_used(&[1]), 1);
        assert_eq!(words_used(&[1, 2, 3]), 3);
        // a large variable that was not written, with used words below it
        assert_eq!(words_used(&[1, 2, 77, 78]), 78);
        assert_eq!(words_used(&[MAX_GAP_WORDS]), MAX_GAP_WORDS);
        assert_eq!(words_used(&[10, 10 + MAX_GAP_WORDS]), 10 + MAX_GAP_WORDS);
        // too far away
        assert_eq!(words_used(&[10, 11 + MAX_GAP_WORDS]), 10);
        // all of it is used
        assert_eq!(words_used(&[200, 400, 600, 800, SIZE]), SIZE);
    }

    #[test]
    fn test_paint() {
        let mut stack = [0; 10];
        let start = stack.as_mut_ptr();
        // SAFETY: these are in the array
        unsafe { paint(start.wrapping_add(2), start.wrapping_add(8)) };
        assert_eq!(stack[..2], [0; 2]);
        assert_eq!(stack[2..8], [STACK_PAINT; 6]);
        assert_eq!(stack[8..], [0; 2]);
    }
}
