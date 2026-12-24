//! Application main loop and entry point

#![no_std]
#![no_main]

extern crate hal;

use hal::{cpu, gpio, watch_dog};

mod stack;
mod startup;

#[unsafe(export_name = "main")]
#[inline(never)]
/// Entry point for the application when the `std` feature is not enabled.
pub extern "C" fn reset() -> ! {
    main();
    panic!("E1");
}

#[inline(never)]
/// Main function that initializes the system and runs the task manager.
fn main() {
    pub const CONSOLE_TX: gpio::Pin = gpio::Pin(cpu::GPIOA, 9);
    pub const CONSOLE_RX: gpio::Pin = gpio::Pin(cpu::GPIOA, 10);

    pub const UI_TX: gpio::Pin = gpio::Pin(cpu::GPIOA, 2);
    pub const UI_RX: gpio::Pin = gpio::Pin(cpu::GPIOA, 3);

    pub const UI_BOOT0: gpio::Pin = gpio::Pin(cpu::GPIOA, 15);
    pub const UI_NRST: gpio::Pin = gpio::Pin(cpu::GPIOB, 3);

    pub const NET_BOOT0: gpio::Pin = gpio::Pin(cpu::GPIOB, 5);
    pub const NET_NRST: gpio::Pin = gpio::Pin(cpu::GPIOB, 4);

    pub const MCLK: gpio::Pin = gpio::Pin(cpu::GPIOA, 8);

    // Must match CLOCK_HSE_FREQ for board-hactar19 in crates/bsp/src/board.rs
    pub const MCLK_FREQ: u32 = 12_000_000;
    pub const CLOCK_HSE_FREQ: u32 = 16_000_000;

    hal::init(CLOCK_HSE_FREQ);

    // Must match CONSOLE_BAUD for board-hactar19 in crates/bsp/src/board.rs.
    // The USB console runs at the same speed because bytes are forwarded one at
    // a time with no buffer, so a slower console would lose data from the UI.
    const UI_BAUD: u64 = 1_000_000;
    const CONSOLE_BAUD: u64 = UI_BAUD;

    hal::uart::init1(CONSOLE_BAUD, CONSOLE_TX, CONSOLE_RX);

    hal::uart::init2(UI_BAUD, UI_RX, UI_TX);

    hal::watch_dog::init();

    const LED_RED_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 4);
    const LED_GREEN_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 6);
    const LED_BLUE_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 7);

    LED_GREEN_PIN.output_push_pull();
    LED_RED_PIN.output_push_pull();
    LED_BLUE_PIN.output_push_pull();

    LED_GREEN_PIN.high();
    LED_RED_PIN.high();
    LED_BLUE_PIN.low(); // turn on blue LED

    hal::clock::configure_mco(MCLK, MCLK_FREQ);

    // Restart the UI and NET chips so they boot with a known BOOT0 level
    // and with MCLK (the UI chip's HSE clock) already running.
    //
    // The chips read their BOOT0 pin only once, just after reset is
    // released, so set BOOT0 before touching reset. Low = run the firmware
    // from flash on the STM32 UI chip.
    UI_BOOT0.output_push_pull();
    NET_BOOT0.output_push_pull();
    UI_BOOT0.low();
    NET_BOOT0.low();

    // NRST lines are open-drain because the target chips also pull their own
    // NRST low when they reset themselves (watchdog, software reset), and a
    // push-pull output would fight that. output_open_drain() also enables
    // the pull-up and starts low, so reset is asserted from here on.
    UI_NRST.output_open_drain();
    NET_NRST.output_open_drain();

    // put chips into reset (already low; kept to make the sequence explicit)
    UI_NRST.low();
    NET_NRST.low();

    {
        let str = concat!(
            "MGMT: Starting\r\n",
            "MGMT: Version ",
            env!("CARGO_PKG_VERSION"),
            " (",
            env!("GIT_VERSION"),
            ")\r\n"
        );
        for c in str.bytes() {
            hal::uart::write1(c);
        }
    }

    // Hold reset for at least 1 ms, far longer than either chip needs (well
    // under 0.1 ms). Each pass takes at least one cycle of the 48 MHz clock.
    for _ in 0..48_000 {
        core::hint::spin_loop();
    }

    // take chips out of reset: the pins let go and the pull-ups bring NRST
    // back up to 3.3 V
    UI_NRST.high();
    NET_NRST.high();

    // TODO this is off in debug as it stop CPU from staying in error state
    if !cfg!(debug_assertions) {
        watch_dog::start();
    } else {
        let str = "MGMT: in DEBUG mode\r\n";
        for c in str.bytes() {
            hal::uart::write1(c);
            watch_dog::alive();
        }
    }

    let w = hal::watch_dog::is_enabled();
    if !w {
        let str = "MGMT: No Watchdog\r\n";
        for c in str.bytes() {
            hal::uart::write1(c);
            watch_dog::alive();
        }
    } else {
        let str = "MGMT: Watchdog Enabled\r\n";
        for c in str.bytes() {
            hal::uart::write1(c);
            watch_dog::alive();
        }
    }

    LED_GREEN_PIN.low(); // turn on green LED
    LED_RED_PIN.high();
    LED_BLUE_PIN.high();

    let (stack_usage, stack_current, stack_reserved) = stack::usage(false);
    let _ = (stack_usage, stack_current, stack_reserved);

    loop {
        if !hal::uart::empty2() {
            let c: u8;
            c = hal::uart::read2();
            if c != 0 {
                hal::uart::write1(c);
            }
        }
        if !hal::uart::empty1() {
            let c: u8;
            c = hal::uart::read1();
            if c != 0 {
                hal::uart::write2(c);
            }
            let local_echo = false;
            if local_echo {
                hal::uart::write1(c);
            }
        }
        watch_dog::alive();
    }
}
