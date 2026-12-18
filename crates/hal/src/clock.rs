//! # Clock Module
//!
//! This module provides functions to initialize and validate the clock configuration for the system.
//! It handles setting up the PLL (Phase-Locked Loop), external clock, and various clock dividers.
//!
//! ## Functions
//!
//! - `init`: Initializes the clock configuration based on the board-specific settings.
//! - `validate`: Validates the clock configuration to ensure it is set up correctly.
//!
//! ## Usage
//!
//! The `init` function should be called during system startup to configure the clock. The `validate` function
//! can be used to check if the clock configuration is correct.
//!

use core::ptr;

use super::cpu;
use super::cpu::*;

#[allow(unused_imports)]
use super::gpio;

pub static MAX_DELAY: u64 = u64::MAX;

#[cfg(all(feature = "stm32f072", feature = "stm32f405"))]
compile_error!("Must specify only a single CPU type featre");

#[cfg(feature = "stm32f072")]
#[inline(never)]
/// Initializes the clock configuration based on the board-specific settings.
pub fn init(hse_clk_freq: u32) {
    let pll_m: u32;
    match hse_clk_freq {
        16_000_000 => {
            // pll_m = 0b0001; // this is a x3 pll mult for 48MHz
            // pll_m = 0b1010; // hack x12 TODO - fails to boot
            pll_m = 0b0100; // hack x6 TODO
        }

        _ => {
            panic!("HSE Clk Freq not supported");
        }
    }

    // Enable HSE
    cpu::write!(RCC.cr[HSEON;1], 1);

    // Wait for HSE to be ready
    while cpu::read!(RCC.cr[HSERDY;1]) == 0 {}

    // Configure PLL
    // NOTE: PLLSRC = 0b01 selects HSI/PREDIV (the internal 8 MHz RC
    // oscillator), not HSE, even though HSE was enabled above. So the
    // system clock is 8 MHz x 6 = 48 MHz. With HSE (0b10) the same
    // multiplier would give 16 MHz x 6 = 96 MHz, above the 48 MHz limit.
    cpu::write!(RCC.cfgr[PLLSRC;2], 1); // HSI/PREDIV as PLL source
    cpu::write!(RCC.cfgr[PLLMUL;4], pll_m); // PLL multiplier
    cpu::write!(RCC.cfgr[PPRE;3], 0b000); // No APB prescaler

    // Enable PLL
    cpu::write!(RCC.cr[PLLON;1], 1);

    // Wait for PLL to be ready
    while cpu::read!(RCC.cr[PLLRDY;1]) == 0 {}

    // Select PLL as system clock source
    cpu::write!(RCC.cfgr[SW;2], 0b10); // PLL as system clock source

    // Wait for PLL to be used as system clock source
    while cpu::read!(RCC.cfgr[SWS;2]) != 0b10 {}
}

// Configures MCO to output half the PLLCLK frequency.
#[cfg(feature = "stm32f072")]
#[inline(never)]
pub fn configure_mco(pin: super::gpio::Pin, mco_freq: u32) {
    // TODO
    assert!(pin.0 == GPIOA as *mut cpu::GpioReg);
    assert!(pin.1 >= 8);

    let pn = pin.1;

    assert!(mco_freq == 24_000_000);

    // Enable GPIOA clock
    cpu::write!(RCC.ahbenr[IOPAEN;1], 1);

    // Configure PA8 as alternate function (MCO)
    cpu::write!(GPIOA.moder[pn*2;2], 0b10); // Set mode to alternate function
    cpu::write!(GPIOA.afrh[(pn-8)*4;4], 0); // Set AF0 for MCO

    // Configure MCO to output PLLCLK/2
    cpu::write!(RCC.cfgr[MCO;4], 0b0111); // Set MCO source to PLLCLK
                                          //cpu::write!(RCC.cfgr[MCO;4], 0b0100); // Set MCO source to SYSCLK

    cpu::write!(RCC.cfgr[PLLNODIV;1], 1); // PLL is NOT devided by 2

    //cpu::write!(RCC.cfgr[MCOPRE;3], 0b000); // MCO No prescaler
    cpu::write!(RCC.cfgr[MCOPRE;3], 0b001); // Set MCO prescaler to divide by 2
                                            //cpu::write!(RCC.cfgr[MCOPRE;3], 0b011); // MCO prescaler set to divide by 8
}

#[cfg(feature = "stm32f072")]
#[inline(never)]
pub fn validate() {}

/// Returns the AHB clock frequency from the active STM32F405 clock configuration.
#[cfg(feature = "stm32f405")]
fn hclk_frequency(hse_hz: u32) -> u32 {
    let sysclk_hz = match cpu::read!(RCC.cfgr[SWS0;2]) {
        0b00 => 16_000_000, // Nominal HSI frequency
        0b01 => {
            assert!(hse_hz != 0, "HSE frequency is unknown");
            hse_hz
        }
        0b10 => {
            let m = cpu::read!(RCC.pllcfgr[PLLM0;6]);
            let n = cpu::read!(RCC.pllcfgr[PLLN0;9]);
            let p_encoded = cpu::read!(RCC.pllcfgr[PLLP0;2]);
            let p = (p_encoded + 1) * 2;
            let source_hz = if cpu::read!(RCC.pllcfgr[PLLSRC;1]) != 0 {
                hse_hz
            } else {
                16_000_000
            };

            assert!(m != 0, "Invalid PLLM");
            assert!(source_hz != 0, "Clock source frequency is unknown");

            // Multiply before dividing to avoid intermediate truncation.
            (source_hz as u64 * n as u64 / (m as u64 * p as u64)) as u32
        }
        _ => panic!("Invalid system clock source"),
    };

    let hpre = cpu::read!(RCC.cfgr[HPRE;4]) as usize;
    let ahb_dividers: [u32; 16] = [1, 1, 1, 1, 1, 1, 1, 1, 2, 4, 8, 16, 64, 128, 256, 512];

    sysclk_hz / ahb_dividers[hpre]
}

/// Returns the STM32F405 APB1 peripheral clock frequency in Hz.
///
/// Supply the board's external HSE frequency. Call after clock initialization,
/// while the clock configuration is stable. This is PCLK1, not the timer clock.
#[cfg(feature = "stm32f405")]
pub fn apb1_frequency(hse_hz: u32) -> u32 {
    let hclk_hz = hclk_frequency(hse_hz);
    let ppre = cpu::read!(RCC.cfgr[PPRE1;3]) as usize;
    let apb_dividers: [u32; 8] = [1, 1, 1, 1, 2, 4, 8, 16];

    hclk_hz / apb_dividers[ppre]
}

/// Returns the STM32F405 APB2 peripheral clock frequency in Hz.
///
/// Supply the board's external HSE frequency. Call after clock initialization,
/// while the clock configuration is stable. This is PCLK2, not the timer clock.
#[cfg(feature = "stm32f405")]
pub fn apb2_frequency(hse_hz: u32) -> u32 {
    let hclk_hz = hclk_frequency(hse_hz);
    let ppre = cpu::read!(RCC.cfgr[PPRE2;3]) as usize;
    let apb_dividers: [u32; 8] = [1, 1, 1, 1, 2, 4, 8, 16];

    hclk_hz / apb_dividers[ppre]
}

#[cfg(feature = "stm32f405")]
#[inline(never)]
/// Initializes the clock configuration based on the board-specific settings.
pub fn init(_hse_clk_freq: u32) {
    #[cfg(feature = "std")]
    let clk_freq: u32 = 0;
    #[cfg(not(feature = "std"))]
    let clk_freq: u32 = _hse_clk_freq;

    let pll_m: u32;
    match clk_freq {
        0 => {
            pll_m = 8;
        }

        12_000_000 => {
            pll_m = 6;
        }

        16_000_000 => {
            pll_m = 8;
        }

        24_000_000 => {
            pll_m = 12;
        }

        _ => {
            panic!("HSE Clk Freq not supported");
        }
    }

    if clk_freq != 0 {
        cpu::write!(RCC.cfgr[SWS0;2], 0b10);
        cpu::write!(RCC.cr[PLLRDY;1], 1);
        cpu::write!(RCC.cr[HSERDY;1], 1);
        cpu::write!(RCC.pllcfgr[PLLSRC;1], 1);
        cpu::write!(RCC.pllcfgr[PLLM0;6], pll_m);
    }

    // setup flash wait states and cache
    {
        // set latency to 5 wait states - NOTE, if voltage is changed, need to change this
        cpu::write!(FLASH.acr[LATENCY;3], 5);

        // enable data, instruction, prefetch cache
        cpu::write!(FLASH.acr[PRFTEN;1], 1);
        cpu::write!(FLASH.acr[ICEN;1], 1);
        cpu::write!(FLASH.acr[DCEN;1], 1);
    }

    // set up external clock and PLL
    {
        // enable HSE
        cpu::write!(RCC.cr[HSEON;1], 1);

        // wait for HSE to be ready
        if clk_freq != 0 {
            while (cpu::read!(RCC.cr[HSERDY;1]) != 1) {}
        }

        // setup main PLL timing for external HSE
        let pll_m: u32 = pll_m;

        let pll_n: u32 = 168;
        let pll_q: u32 = 7;

        assert!(pll_q >= 2);
        assert!(pll_q <= 15);
        assert!(pll_n >= 50);
        assert!(pll_n <= 432);
        assert!(pll_m >= 2);
        assert!(pll_m <= 63);

        cpu::write!(RCC.pllcfgr[PLLQ0;4], pll_q );
        cpu::write!(RCC.pllcfgr[PLLM0;6], pll_m );
        cpu::write!(RCC.pllcfgr[PLLN0;9], pll_n );

        // set main division factor to 2
        cpu::write!(RCC.pllcfgr[PLLP0;2], 0b00);

        // select HSE
        cpu::write!(RCC.pllcfgr[PLLSRC;1], 0b1);

        // enable PLL
        cpu::write!(RCC.cr[PLLON;1], 0b1);
        // wait for PLL to be ready
        if clk_freq != 0 {
            while (cpu::read!(RCC.cr[PLLRDY;1]) != 1) {}
        }

        // setup clock usage and dividers
        // sys clock div 1
        cpu::write!(RCC.cfgr[HPRE;4], 0b0000);
        // APB1 Clk Div = 4
        cpu::write!(RCC.cfgr[PPRE1;3], 0b101);
        // APB2 Clk Div = 2
        cpu::write!(RCC.cfgr[PPRE2;3], 0b100);

        // switch clock to PLL
        cpu::write!(RCC.cfgr[SW0;2], 0b10 );

        // wait for clock to switch to PLL
        if clk_freq != 0 {
            while (cpu::read!(RCC.cfgr[SWS0;2]) != 0b10) {}
        }
    }
}

#[cfg(feature = "stm32f405")]
#[inline(never)]
/// Validates the clock configuration to ensure it is set up correctly.
pub fn validate() {
    // Check if HSE is ready
    //if board::info::HAS_RCC {
    //    if cpu::read!(RCC.cr[HSERDY;1]) != 1 {
    //        panic!("HSE not ready");
    //    }
    //}

    // Check if PLL is ready
    //if board::info::HAS_RCC {
    //    if cpu::read!(RCC.cr[PLLRDY;1]) != 1 {
    //        panic!("PLL not ready");
    //    }
    //}

    // Check if PLL source is HSE
    // seems like this can not be read after it is enabled
    //if cpu::read!(RCC.pllcfgr[PLLSRC;1]) != 1 {
    //    panic!("PLL source not set to HSE");
    //}

    // Check if PLL M is set correctly
    // seems like this can not be read after it is enabled
    //if read!(RCC.pllcfgr[PLLM0;6]) != board::info::CLOCK_PLL_M {
    //    panic!("PLL M not set correctly");
    //}

    // Check if PLL N is set to 168
    if read!(RCC.pllcfgr[PLLN0;9]) != 168 {
        panic!("PLL N not set to 168");
    }

    // Check if PLL P is set to 2
    if read!(RCC.pllcfgr[PLLP0;2]) != 0 {
        panic!("PLL P not set to 2");
    }

    // Check if PLL Q is set to 4
    if read!(RCC.pllcfgr[PLLQ0;4]) != 7 {
        panic!("PLL Q not set to 7");
    }

    // Check if system clock mux is set to PLL
    if cpu::read!(RCC.cfgr[SWS0;2]) != 0b10 {
        panic!("System clock not set to PLL");
    }

    // Check AHB prescaler
    if cpu::read!(RCC.cfgr[HPRE;4]) != 0b0000 {
        panic!("AHB prescaler not set to 1");
    }

    // Check APB1 prescaler
    if cpu::read!(RCC.cfgr[PPRE1;3]) != 0b101 {
        panic!("APB1 prescaler not set to 4");
    }

    // Check APB2 prescaler
    if cpu::read!(RCC.cfgr[PPRE2;3]) != 0b100 {
        panic!("APB2 prescaler not set to 2");
    }
}
