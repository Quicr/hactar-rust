//! # Display Module
//!
//! This module provides functionality for controlling the display on the board.
//!
//! ## Functions
//!
//! - `size`: Returns the width and height of the display.
//! - `draw_bitmap`: Draws a bitmap at a specified position.
//!
//! ## Example
//!
//! ```rust
//! use bsp::display::Display;
//!
//! let display = Display::new();
//! display.init();
//!
//! display.draw_bitmap( &[0xFFFF; 240 * 320/10], 0,0, 240, 320/10 );
//!
//! while !display.ready() {}
//! ```
//!

extern crate hal;

#[cfg(feature = "std")]
extern crate std;

use crate::board;
//use crate::board::info::DISP_NUM_ROWS;

/// Struct keeping track of the display state
pub struct Display {}

impl Display {
    #[inline(never)]
    pub fn new() -> Self {
        Display {}
    }

    #[inline(never)]
    pub fn init(&self) {
        if !board::info::HAS_DISP {
            return;
        }
        board::info::DISP_CS.output_push_pull();
        board::info::DISP_CS.low(); // chip select

        board::info::DISP_DC.output_push_pull();
        board::info::DISP_DC.high(); // high for data

        board::info::DISP_BL.output_push_pull();
        board::info::DISP_BL.high(); // backlight on

        board::info::DISP_NRST.output_push_pull();
        board::info::DISP_NRST.low(); // put into reset
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 50_000 {} // TODO needed ?
        board::info::DISP_NRST.high(); // take out of reset
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 120_000 {} // TODO needed ?

        hal::spi::init1(
            board::info::SPI1_FREQ,
            board::info::SPI1_SCK,
            board::info::SPI1_MOSI,
        );

        ili9341::setup();
    }

    /// Returns the width and height of the display.
    pub fn size(&self) -> (u32, u32) {
        (
            crate::board::info::DISP_NUM_COLS as u32,
            crate::board::info::DISP_NUM_ROWS as u32,
        )
    }

    /// Returns whether the display is ready to accept the next draw_bitmap command_data.
    pub fn ready(&self) -> bool {
        true
    }

    /// Draws a bitmap at a specified position.
    ///
    /// This is an async call that starts a DMA transfer to the display controller and
    /// ready will return false until the transfer is complete.
    pub fn draw_bitmap(&self, bitmap: &[u16], x: usize, y: usize, width: usize, height: usize) {
        if !board::info::HAS_DISP {
            return;
        }

        assert!(x + width <= crate::board::info::DISP_NUM_COLS);
        assert!(y + height <= crate::board::info::DISP_NUM_ROWS);

        let start_row: usize = (board::info::DISP_NUM_ROWS) - 1 - y - (height - 1);
        let start_row_low: u8 = (start_row & 0xFF) as u8;
        let start_row_high: u8 = ((start_row >> 8) & 0xFF) as u8;

        let end_row: usize = (board::info::DISP_NUM_ROWS) - 1 - y;
        let end_row_low: u8 = (end_row & 0xFF) as u8;
        let end_row_high: u8 = ((end_row >> 8) & 0xFF) as u8;

        let start_col: usize = x;
        let end_col: usize = x + width - 1;
        let start_col_low: u8 = (start_col & 0xFF) as u8;
        let start_col_high: u8 = ((start_col >> 8) & 0xFF) as u8;
        let end_col_low: u8 = (end_col & 0xFF) as u8;
        let end_col_high: u8 = ((end_col >> 8) & 0xFF) as u8;

        ili9341::command_data(
            ili9341::command_data::ColumnAddrSet,
            &[start_col_high, start_col_low, end_col_high, end_col_low],
        );

        ili9341::command_data(
            ili9341::command_data::PageAddrSet,
            &[start_row_high, start_row_low, end_row_high, end_row_low],
        );

        ili9341::command_wide_data(ili9341::command_data::MemoryWrite, &bitmap);
        ili9341::command(ili9341::command_data::NoOp);
    }
}

mod ili9341 {
    use crate::board;

    #[allow(dead_code)]
    pub enum command_data {
        NoOp = 0x00,       // No operation
        SwReset = 0x01,    // Software reset
        SleepOut = 0x11,   // Sleep out
        NormalMode = 0x13, // Normal mode

        GammaSet = 0x26,      // Gamma set
        DisplayOff = 0x28,    // Display off
        DisplayOn = 0x29,     // Display on
        ColumnAddrSet = 0x2A, // Column address set
        PageAddrSet = 0x2B,   // Page address set
        MemoryWrite = 0x2C,   // Memory write

        PixelFormatSet = 0x3A,   // Pixel format set
        MemoryAccessCtrl = 0x36, // Memory access control

        SetTearingEffectLineOff = 0x34, // Tearing effect line off
        SetTearingEffectLineOn = 0x35,  // Tearing effect line on

        SetTearScanline = 0x44, // Set tear scanline

        FrameRateCtrl = 0xB1, // Frame rate control (In normal mode/Full colors)
        DisplayFunctionCtrl = 0xB6, // Display function control

        PowerCtrl1 = 0xC0, // Power control 1
        PowerCtrl2 = 0xC1, // Power control 2 (C1h)
        VcomCtrl1 = 0xC5,  // VCOM control 1 (C5h)
        VcomCtrl2 = 0xC7,  // VCOM control 2 (C7h)
        PowerCtrlA = 0xCB, // Power control A (CBh)
        PowerCtrlB = 0xCF, // Power control B (CFh)

        PositiveGammaCorrect = 0xE0, // Positive gamma correction
        NegativeGammaCorrect = 0xE1, // Negative gamma correction

        DriverTimingCtrlA = 0xE8, // Driver timing control A (E8h)
        DriverTimingCtrlB = 0xEA, // Driver timing control B (EAh)
        PowerOnSeqCtrl = 0xED,    // Power on sequence control (EDh)

        Enable3GammaCtrl = 0xF2, // Enable 3 gamma control (F2h)
        PumpRatioCtrl = 0xF7,    // Pump ratio control (F7h)
    }

    pub fn command(cmd: command_data) {
        let c: [u8; 1] = [cmd as u8];
        board::info::DISP_DC.low();

        hal::spi::write1(&c);
    }

    pub fn command_data(cmd: command_data, paramters: &[u8]) {
        // Send a command_data to the display
        let c: [u8; 1] = [cmd as u8];

        board::info::DISP_DC.low(); // command_data
        hal::spi::write1(&c);

        board::info::DISP_DC.high(); // data
        hal::spi::write1(paramters);
    }

    pub fn command_wide_data(cmd: command_data, paramters: &[u16]) {
        // Send a command_data to the display
        let c: [u8; 1] = [cmd as u8];

        board::info::DISP_DC.low(); // command_data
        hal::spi::write1(&c);

        board::info::DISP_DC.high(); // data
        hal::spi::write1_wide(paramters);
    }

    pub fn data_wide(data: &[u16]) {
        board::info::DISP_DC.high();

        hal::spi::write1_wide(data);
    }

    pub fn setup() {
        //LCD_2IN4_Write_Command(0x01); //Software reset
        command(command_data::SwReset);
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 5_000 {}

        command_data(command_data::PowerCtrlA, &[0x39, 0x2C, 0x00, 0x34, 0x02]);

        command_data(command_data::PowerCtrlB, &[0x00, 0xC1, 0x30]);

        //command_data(command_data::PowerCtrl1, &[0x1D]); // or 0x23 ???
        command_data(command_data::PowerCtrl1, &[0x23]);

        //command_data(command_data::PowerCtrl2, &[0x12]); // or 0x10 ???
        command_data(command_data::PowerCtrl2, &[0x10]);

        command_data(command_data::PowerOnSeqCtrl, &[0x64, 0x03, 0x12, 0x81]);

        command_data(command_data::PumpRatioCtrl, &[0x20]);

        //command_data(command_data::DriverTimingCtrlA, &[0x85, 0x00, 0x79]); // 78 or 79 ???
        command_data(command_data::DriverTimingCtrlA, &[0x85, 0x00, 0x78]);

        command_data(command_data::DriverTimingCtrlB, &[0x00, 0x00]);

        //command_data(command_data::VcomCtrl1, &[0x33, 0x3F]); // or 3e,28
        command_data(command_data::VcomCtrl1, &[0x3e, 0x28]);

        //command_data(command_data::VcomCtrl2, &[0x92]); // or 86 ???
        command_data(command_data::VcomCtrl2, &[0x86]);

        //command_data(command_data::MemoryAccessCtrl, &[0x08]); // or 0x48 or 0x88
        command_data(command_data::MemoryAccessCtrl, &[0x48]); // or 0x48 or 0x88

        // set to 5-6-6 pixel format (16 bits per pixel)
        command_data(command_data::PixelFormatSet, &[0x55]);

        //command_data(command_data::FrameRateCtrl, &[0x00, 0x12]); // or 18
        command_data(command_data::FrameRateCtrl, &[0x00, 0x18]);

        // TODO takes 4 parameters
        //command_data(command_data::DisplayFunctionCtrl, &[0x0A, 0xA2]); // perhaps  0x08, 0x82, 0x27 ???
        command_data(command_data::DisplayFunctionCtrl, &[0x08, 0x82, 0x27, 0x01]);

        command_data(command_data::SetTearScanline, &[0x02]);

        command_data(command_data::Enable3GammaCtrl, &[0x00]);

        command_data(command_data::GammaSet, &[0x01]);

        command_data(
            command_data::PositiveGammaCorrect,
            &[
                // 0x0F, 0x22, 0x1C, 0x1B, 0x08, 0x0F, 0x48, 0xB8,
                // 0x34, 0x05, 0x0C, 0x09, 0x0F, 0x07, 0x00
                // alternative values
                0x0F, 0x31, 0x2B, 0x0C, 0x0E, 0x08, 0x4E, 0xF1, 0x37, 0x07, 0x10, 0x03, 0x0E, 0x09,
                0x00,
            ],
        );

        command_data(
            command_data::NegativeGammaCorrect,
            &[
                // 0x00, 0x23, 0x24, 0x07, 0x10, 0x07, 0x38, 0x47,
                // 0x4B, 0x0A, 0x13, 0x06, 0x30, 0x38, 0x0F
                // alternative values
                0x00, 0x0E, 0x14, 0x03, 0x11, 0x07, 0x31, 0xC1, 0x48, 0x08, 0x0F, 0x0C, 0x31, 0x36,
                0x0F,
            ],
        );

        command(command_data::NormalMode);

        command(command_data::SleepOut);
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 120_000 {}

        command(command_data::DisplayOn);

        if true {
            // clear to black

            for r in 0..320 {
                command_data(command_data::ColumnAddrSet, &[0x00, 0x00, 0x00, 0xEF]); // EF=239

                let r1 = (r >> 8) as u8;
                let r0: u8 = (r & 0xFF) as u8;

                command_data(command_data::PageAddrSet, &[r1, r0, r1, r0]); // 13F=319
                command(command_data::MemoryWrite);

                for _ in 0..240 {
                    let data = [0x0000u16; 1];
                    data_wide(&data);
                }
                command(command_data::NoOp);
            }
        }

        if true {
            // test pattern

            command_data(command_data::ColumnAddrSet, &[0x00, 10, 0x00, 100]); // EF=239
            command_data(command_data::PageAddrSet, &[0x00, 10, 0x00, 60]); // 13F=319

            // let data = [0xFFu8; 90 * 40 * 2];
            command(command_data::MemoryWrite);
            for _ in 0..(90 * 40 * 2) {
                let data = [0xFFFFu16; 1];
                data_wide(&data);
            }
            command(command_data::NoOp);

            command_data(command_data::ColumnAddrSet, &[0x00, 90, 0x00, 90 + 50]); // EF=239
            command_data(command_data::PageAddrSet, &[0x00, 40, 0x00, 40 + 50]); // 13F=319

            // let data = [ 0xF800u16; 50 * 50]; // red
            // let data = [0x03E0u16; 50 * 50]; // green
            // let data = [0x001Fu16; 50 * 50]; // blue
            command(command_data::MemoryWrite);
            for _ in 0..(50 * 50) {
                let data = [0x03E0u16; 1];
                data_wide(&data);
            }
            command(command_data::NoOp);
        }
    }
}
