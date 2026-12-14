#[allow(unused_imports)]
use core::ptr;

#[allow(unused_imports)]
use super::cpu;
pub use super::cpu::*;
use super::gpio;

#[cfg(feature = "stm32f405")]
#[allow(unused_imports)]
use super::cpu::SPI as SPI1;

#[cfg(feature = "stm32f072")]
#[inline(never)]
pub fn init1(spi_freq: u32, scl_pin: gpio::Pin, sda_pin: gpio::Pin) {
    let _ = (spi_freq, scl_pin, sda_pin);
    assert!(false);
}

#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn init1(spi_freq: u32, scl_pin: gpio::Pin, sda_pin: gpio::Pin) {
    // enable clock for SPI1
    cpu::write!(RCC.apb2enr[SPI1EN;1], 0b1);

    // set up pins - AF from Figur 26 of RM0090 Reference Manual
    // also see table 9 "Alternate function mapping" table of the datasheet stm32f405zg.pdf
    scl_pin.alt_fun(5, true); // AF5 for PA5 is SPI1_SCK
    sda_pin.alt_fun(5, true); // AF5 for PA7 is SPI1_MOSI
    assert!(scl_pin.0 == gpio::GPIOA);
    assert!(sda_pin.0 == gpio::GPIOA);
    assert!(scl_pin.1 == 5);
    assert!(sda_pin.1 == 7);

    // set up the SPI
    cpu::write!(SPI1.cr1[DFF;1], 0b0); // set to 8 bit frame
    cpu::write!(SPI1.cr1[LSBFIRST;1], 0b0); // set MSB send first
    cpu::write!(SPI1.cr1[RXONLY;1], 0b0); // set to full duplex
    cpu::write!(SPI1.cr1[CRCEN;1], 0b0); // disable CRC

    // SPI1 is clocked from APB2 (84 MHz); BR divides it by 2^(BR+1).
    // spi_freq is only checked here: the divider below is fixed.
    // TODO - Brett has SPI at about 2.5 Mhz not 10 MHz
    assert!(spi_freq >= 48_000_000 / 8);
    //cpu::write!( SPI1.cr1[BR;3] , 0b100 ); // 84 MHz / 32 = 2.6 MHz
    cpu::write!( SPI1.cr1[BR;3] , 0b010 ); // 84 MHz / 8 = 10.5 MHz

    cpu::write!( SPI1.cr1[MSTR;1] , 0b1 ); // set to master mode
    cpu::write!(SPI1.cr1[BIDIMODE;1], 0b1); // set BIDIMODE to 1 line both directions
    cpu::write!(SPI1.cr1[BIDIOE;1], 0b1); // set BIDIOE to output

    cpu::write!( SPI1.cr1[SSM;1] , 0b1 );
    cpu::write!( SPI1.cr1[SSI;1] , 0b1 );

    cpu::write!( SPI1.cr1[CPOL;1] , 0b0 ); // low when idle
    cpu::write!( SPI1.cr1[CPHA;1] , 0b0 ); // sample on rising edge

    cpu::write!( SPI1.cr1[SPE;1] , 0b0 ); // do ot enable SPI yet
    cpu::write!( SPI1.cr1[SPE;1] , 0b1 ); // enable SPI
}

// Selects 8-bit (false) or 16-bit (true) SPI frames. RM0090 only allows DFF
// to change while the SPI is disabled, so when the size differs this waits
// for the last frame to finish and clears SPE around the change. The size is
// left as set, so back-to-back writes of the same width cost nothing here.
#[cfg(feature = "stm32f405")]
#[inline(always)]
fn set_frame_wide(wide: bool) {
    let dff = wide as u32;
    if cpu::read!(SPI1.cr1[DFF;1]) == dff {
        return;
    }
    while cpu::read!(SPI1.sr[TXE;1]) == 0 {}
    while cpu::read!(SPI1.sr[BSY;1]) != 0 {}
    cpu::write!(SPI1.cr1[SPE;1], 0b0);
    cpu::write!(SPI1.cr1[DFF;1], dff);
    cpu::write!(SPI1.cr1[SPE;1], 0b1);
}

// Waits until the last frame has left the shift register, so the caller can
// safely change chip select or data/command lines.
#[cfg(feature = "stm32f405")]
#[inline(always)]
fn wait_idle() {
    while cpu::read!(SPI1.sr[TXE;1]) == 0 {}
    while cpu::read!(SPI1.sr[BSY;1]) != 0 {}
}

#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn write1(data: &[u8]) {
    set_frame_wide(false);

    for &d in data {
        // wait for room in the transmit buffer, then send 8 bits
        while cpu::read!(SPI1.sr[TXE;1]) == 0 {}
        cpu::write!(SPI1.dr, d as u32);
    }

    wait_idle();
}

#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn write1_wide(data: &[u16]) {
    set_frame_wide(true);

    for &d in data {
        // wait for room in the transmit buffer, then send 16 bits
        while cpu::read!(SPI1.sr[TXE;1]) == 0 {}
        cpu::write!(SPI1.dr, d as u32);
    }

    wait_idle();
}

/// Sends the same 16-bit word `count` times, back to back.
///
/// Used to fill display areas with one colour without a buffer: stack use is
/// constant no matter how large `count` is.
#[cfg(feature = "stm32f405")]
#[inline(never)]
pub fn write1_wide_repeat(value: u16, count: usize) {
    set_frame_wide(true);

    for _ in 0..count {
        while cpu::read!(SPI1.sr[TXE;1]) == 0 {}
        cpu::write!(SPI1.dr, value as u32);
    }

    wait_idle();
}
