//! A simple Fibonacci function.

#[cfg(feature = "std")]
extern crate std;

extern crate bsp;

use bsp::debug;
use bsp::led;
use bsp::led::Color;
use nstd::log::info;

#[inline(never)]
/// Function to test performance using the Fibonacci calculation.
#[allow(dead_code)]
pub fn fib_test() {
    // Old test data from Jan 2025
    //   fib*34) getting 1.630 s on dev
    //   fib(34) getting 0.798 s on rel. Now getting 764 mS - no idea what changed
    // Test data from Dec 24, 2025 on EV19
    //      dev build fib(34): 1663 mS
    //  release build fib(34): 797 mS

    bsp::led::set(Color::Teal);

    debug::set(0, true);
    let start_time = hal::timer::current_time();
    fib(34);
    let end_time = hal::timer::current_time();
    debug::set(0, false);

    led::set(Color::Blue);

    let duration = end_time.sub(start_time);
    let duration_ms = (duration.as_u64()) / 1000; // convert to mS
    info!("Duration fib(34): {} mS", duration_ms);
}

#[inline(never)]
/// calculate the x'th Fibonacci number
pub fn fib(x: usize) -> u32 {
    if x > 2 {
        fib(x - 1) + fib(x - 2)
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fib_sanity_check() {
        let result = fib(6);
        assert_eq!(result, 8);
    }
}
