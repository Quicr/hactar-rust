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
//! display.draw_bitmap( &[0xFFFF; 320 * 240/10], 0,0, 320, 240/10 );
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

    /// Returns whether the display is ready to accept the next draw_bitmap command.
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

        assert!(width > 0 && height > 0);
        assert!(x + width <= crate::board::info::DISP_NUM_COLS);
        assert!(y + height <= crate::board::info::DISP_NUM_ROWS);
        assert!(bitmap.len() == width * height);

        // the panel's rows run bottom to top
        let start_row: usize = (board::info::DISP_NUM_ROWS) - 1 - y - (height - 1);
        let end_row: usize = (board::info::DISP_NUM_ROWS) - 1 - y;

        ili9341::set_window(x, x + width - 1, start_row, end_row);
        ili9341::command_data_wide(ili9341::Command::MemoryWrite, bitmap);
        ili9341::command(ili9341::Command::NoOp);
    }
}

mod ili9341 {
    use crate::board;

    #[allow(dead_code)]
    pub enum Command {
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

    /// Sends a command with no parameters.
    pub fn command(cmd: Command) {
        board::info::DISP_DC.low(); // command
        hal::spi::write1(&[cmd as u8]);
    }

    /// Sends a command followed by 8-bit parameters.
    pub fn command_data(cmd: Command, parameters: &[u8]) {
        command(cmd);

        board::info::DISP_DC.high(); // data
        hal::spi::write1(parameters);
    }

    /// Sends a command followed by 16-bit data, such as pixels.
    pub fn command_data_wide(cmd: Command, data: &[u16]) {
        command(cmd);

        board::info::DISP_DC.high(); // data
        hal::spi::write1_wide(data);
    }

    /// Sets the drawing window, inclusive on both ends, so that the next
    /// MemoryWrite fills it left to right, top to bottom.
    pub fn set_window(start_col: usize, end_col: usize, start_row: usize, end_row: usize) {
        // MADCTL.MV selects landscape addressing: 320 columns by 240 pages.
        assert!(start_col <= end_col && end_col < board::info::DISP_NUM_COLS);
        assert!(start_row <= end_row && end_row < board::info::DISP_NUM_ROWS);

        let c0 = (start_col as u16).to_be_bytes();
        let c1 = (end_col as u16).to_be_bytes();
        let r0 = (start_row as u16).to_be_bytes();
        let r1 = (end_row as u16).to_be_bytes();

        command_data(Command::ColumnAddrSet, &[c0[0], c0[1], c1[0], c1[1]]);
        command_data(Command::PageAddrSet, &[r0[0], r0[1], r1[0], r1[1]]);
    }

    /// Fills a window with one colour. Streams the pixels straight to the
    /// SPI, so it needs no buffer however large the window is.
    pub fn fill_rect(
        start_col: usize,
        end_col: usize,
        start_row: usize,
        end_row: usize,
        color: u16,
    ) {
        set_window(start_col, end_col, start_row, end_row);
        command(Command::MemoryWrite);

        board::info::DISP_DC.high(); // data
        let pixels = (end_col - start_col + 1) * (end_row - start_row + 1);
        hal::spi::write1_wide_repeat(color, pixels);

        command(Command::NoOp);
    }

    pub fn setup() {
        //LCD_2IN4_Write_Command(0x01); //Software reset
        command(Command::SwReset);
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 5_000 {}

        command_data(Command::PowerCtrlA, &[0x39, 0x2C, 0x00, 0x34, 0x02]);

        command_data(Command::PowerCtrlB, &[0x00, 0xC1, 0x30]);

        //command_data(Command::PowerCtrl1, &[0x1D]); // or 0x23 ???
        command_data(Command::PowerCtrl1, &[0x23]);

        //command_data(Command::PowerCtrl2, &[0x12]); // or 0x10 ???
        command_data(Command::PowerCtrl2, &[0x10]);

        command_data(Command::PowerOnSeqCtrl, &[0x64, 0x03, 0x12, 0x81]);

        command_data(Command::PumpRatioCtrl, &[0x20]);

        //command_data(Command::DriverTimingCtrlA, &[0x85, 0x00, 0x79]); // 78 or 79 ???
        command_data(Command::DriverTimingCtrlA, &[0x85, 0x00, 0x78]);

        command_data(Command::DriverTimingCtrlB, &[0x00, 0x00]);

        //command_data(Command::VcomCtrl1, &[0x33, 0x3F]); // or 3e,28
        command_data(Command::VcomCtrl1, &[0x3e, 0x28]);

        //command_data(Command::VcomCtrl2, &[0x92]); // or 86 ???
        command_data(Command::VcomCtrl2, &[0x86]);

        // MV | BGR: swap rows/columns for the board's 320x240 landscape bounds.
        // With MV set, MX (0x40) flips the image top to bottom and MY (0x80) flips it
        // left to right.
        command_data(Command::MemoryAccessCtrl, &[0x28]);

        // set to 5-6-6 pixel format (16 bits per pixel)
        command_data(Command::PixelFormatSet, &[0x55]);

        //command_data(Command::FrameRateCtrl, &[0x00, 0x12]); // or 18
        command_data(Command::FrameRateCtrl, &[0x00, 0x18]);

        // TODO takes 4 parameters
        //command_data(Command::DisplayFunctionCtrl, &[0x0A, 0xA2]); // perhaps  0x08, 0x82, 0x27 ???
        command_data(Command::DisplayFunctionCtrl, &[0x08, 0x82, 0x27, 0x01]);

        command_data(Command::SetTearScanline, &[0x02]);

        command_data(Command::Enable3GammaCtrl, &[0x00]);

        command_data(Command::GammaSet, &[0x01]);

        command_data(
            Command::PositiveGammaCorrect,
            &[
                // 0x0F, 0x22, 0x1C, 0x1B, 0x08, 0x0F, 0x48, 0xB8,
                // 0x34, 0x05, 0x0C, 0x09, 0x0F, 0x07, 0x00
                // alternative values
                0x0F, 0x31, 0x2B, 0x0C, 0x0E, 0x08, 0x4E, 0xF1, 0x37, 0x07, 0x10, 0x03, 0x0E, 0x09,
                0x00,
            ],
        );

        command_data(
            Command::NegativeGammaCorrect,
            &[
                // 0x00, 0x23, 0x24, 0x07, 0x10, 0x07, 0x38, 0x47,
                // 0x4B, 0x0A, 0x13, 0x06, 0x30, 0x38, 0x0F
                // alternative values
                0x00, 0x0E, 0x14, 0x03, 0x11, 0x07, 0x31, 0xC1, 0x48, 0x08, 0x0F, 0x0C, 0x31, 0x36,
                0x0F,
            ],
        );

        command(Command::NormalMode);

        command(Command::SleepOut);
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 120_000 {}

        command(Command::DisplayOn);

        // clear to black
        fill_rect(
            0,
            board::info::DISP_NUM_COLS - 1,
            0,
            board::info::DISP_NUM_ROWS - 1,
            0x0000,
        );

        // test pattern (other colours: red 0xF800, blue 0x001F)
        fill_rect(10, 100, 10, 60, 0xFFFF); // white
        fill_rect(90, 140, 40, 90, 0x03E0); // green
    }
}
