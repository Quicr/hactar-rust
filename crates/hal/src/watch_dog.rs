use core::ptr;

use super::cpu;
pub use super::cpu::*;

/// Does nothing: the watchdog is configured and enabled by `start()`.
pub fn init() {}

pub fn is_enabled() -> bool {
    let v = cpu::read!( WWDG.cr[WDGA;1] );
    v != 0
}

#[cfg(feature = "stm32f072")]
pub fn start() {
    cpu::write!( RCC.apb1enr[WWDGEN;1], 1 ); // turn on clock for WWDG

    cpu::write!( DBGMCU.apb1_fz[DBG_WWDG_STOP;1],0b1);

    cpu::write!( WWDG.cfr[EWI;1]  , 0b0 ); // no interupt
    cpu::write!( WWDG.cfr[WDGTB;2]  , 0b11 ); // Div 8 prescaler
    cpu::write!( WWDG.cfr[W;7]  , 0x7F ); // window range

    cpu::write!( WWDG.cr[T;7]  , 0x7F ); // set counter
    cpu::write!( WWDG.cr[WDGA;1] , 0b1 ); // enable

    // The WWDG resets the chip when the counter drops from 0x40 to 0x3F,
    // so starting at 0x7F gives 64 ticks. With a 48 MHz APB clock and the
    // 1/8 prescaler, one tick is 4096 * 8 / 48_000_000 = 683 us, so
    // alive() must be called at least every 64 * 683 us = 43.7 ms.
}

#[cfg(feature = "stm32f405")]
pub fn start() {
    cpu::write!(RCC.apb1enr[WWDGEN;1], 1 ); // turn on clock for WWDG

    cpu::write!( DBG.dbgmcu_apb1_fz[DBG_WWDG_STOP;1],0b1);

    cpu::write!( WWDG.cfr[EWI;1]  , 0b0 ); // no interupt
    cpu::write!( WWDG.cfr[WDGTB0;2]  , 0b11 ); // Div 8 prescaler
    cpu::write!( WWDG.cfr[W;7]  , 0x7F ); // set window range

    cpu::write!( WWDG.cr[T;7]  , 0x7F ); // set counter
    cpu::write!( WWDG.cr[WDGA;1] , 0b1 ); // enable
}

/// Resets the WWDG (Window Watchdog) counter to prevent a system reset.
///
pub fn alive() {
    cpu::write!(WWDG.cr[T;7], 0x7F);
}
