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
        // Write the pixels into the window, one 16-bit 5-6-5 value each.
        ili9341::command_data_wide(ili9341::Command::MemoryWrite, bitmap);
        // End the memory write.
        ili9341::command(ili9341::Command::NoOp);
    }
}

mod ili9341 {
    use crate::board;

    /// ILI9341 command codes.
    ///
    /// Section and page numbers refer to `doc/ILI9341.pdf`. Commands from 0xB0
    /// up are extended registers: they are only accepted when the controller's
    /// EXTC pin is high.
    #[allow(dead_code)]
    pub enum Command {
        /// NOP (8.2.1, p89). No parameters. Has no effect on the display, but
        /// terminates a memory write or read.
        NoOp = 0x00,
        /// SWRESET (8.2.2, p90). No parameters. Resets registers to their
        /// software reset defaults and enters sleep mode; frame memory,
        /// MADCTL and the pixel format are kept. Wait 5 ms before the next
        /// command, or 120 ms before SleepOut if the display was awake.
        SwReset = 0x01,
        /// SLPOUT (8.2.12, p101). No parameters. Leaves sleep mode: starts the
        /// DC/DC converter, oscillator and panel scanning. Wait 5 ms before the
        /// next command; reaching full sleep out takes 120 ms.
        SleepOut = 0x11,
        /// NORON (8.2.14, p104). No parameters. Normal display mode, that is,
        /// partial mode off.
        NormalMode = 0x13,

        /// GAMSET (8.2.17, p107). 1 parameter: the fixed gamma curve. Only 0x01
        /// (curve 1, gamma 2.2) is defined.
        GammaSet = 0x26,
        /// DISPOFF (8.2.18, p108). No parameters. Blanks the panel; frame memory
        /// is kept.
        DisplayOff = 0x28,
        /// DISPON (8.2.19, p109). No parameters. Shows frame memory on the panel.
        DisplayOn = 0x29,
        /// CASET (8.2.20, p110). 4 parameters: start column then end column
        /// (inclusive), each 16 bits, high byte first.
        ColumnAddrSet = 0x2A,
        /// PASET (8.2.21, p112). 4 parameters: start page (row) then end page
        /// (inclusive), each 16 bits, high byte first.
        PageAddrSet = 0x2B,
        /// RAMWR (8.2.22, p114). Any number of pixels. Writes frame memory from
        /// the start of the CASET/PASET window; any other command ends the write.
        MemoryWrite = 0x2C,

        /// COLMOD / PIXSET (8.2.33, p134). 1 parameter: bits 6:4 DPI, the RGB
        /// interface format, and bits 2:0 DBI, the MCU interface format.
        /// 0b101 is 16 bits per pixel, 0b110 is 18.
        PixelFormatSet = 0x3A,
        /// MADCTL (8.2.29, p127). 1 parameter:
        /// - bit 7 MY: row address order
        /// - bit 6 MX: column address order
        /// - bit 5 MV: row/column exchange
        /// - bit 4 ML: vertical refresh order
        /// - bit 3 BGR: colour filter order, 0 = RGB, 1 = BGR
        /// - bit 2 MH: horizontal refresh order
        MemoryAccessCtrl = 0x36,

        /// TEOFF (8.2.27, p124). No parameters. Turns off the tearing effect (TE)
        /// output signal.
        SetTearingEffectLineOff = 0x34,
        /// TEON (8.2.28, p125). 1 parameter: bit 0 M, 0 = TE signals vertical
        /// blanking only, 1 = both vertical and horizontal blanking.
        SetTearingEffectLineOn = 0x35,

        /// Set_Tear_Scanline (8.2.36, p139). 2 parameters: bit 8, then bits 7:0,
        /// of the scan line STS at which the TE output is asserted. Also turns
        /// the TE output on.
        SetTearScanline = 0x44,

        /// FRMCTR1 (8.3.2, p155), for normal mode/full colours. 2 parameters:
        /// 1. bits 1:0 DIVA: oscillator divider, 1, 2, 4 or 8
        /// 2. bits 4:0 RTNA: clocks per line, 16 to 31
        FrameRateCtrl = 0xB1,
        /// DISCTRL (8.3.7, p164). 4 parameters:
        /// 1. bits 3:2 PTG: scan mode in the non-display area; bits 1:0 PT:
        ///    source/VCOM output there in partial mode
        /// 2. bit 7 REV: 1 = normally white panel; bit 6 GS: gate scan direction;
        ///    bit 5 SS: source shift direction; bit 4 SM: gate pin arrangement;
        ///    bits 3:0 ISC: interval scan cycle, 2 * ISC + 1 frames
        /// 3. bits 5:0 NL: lines driven, 8 * (NL + 1)
        /// 4. bits 5:0 PCDIV: external fosc = DOTCLK / (2 * (PCDIV + 1))
        DisplayFunctionCtrl = 0xB6,

        /// PWCTRL1 (8.3.16, p178). 1 parameter: bits 5:0 VRH, the GVDD level that
        /// VCOM and the grayscale voltages are derived from.
        /// GVDD = 2.85 V + VRH * 0.05 V, for VRH of 3 or more.
        PowerCtrl1 = 0xC0,
        /// PWCTRL2 (8.3.17, p179). 1 parameter: bits 2:0 BT, the step-up factors
        /// that generate DDVDH, VGH and VGL from VCI.
        PowerCtrl2 = 0xC1,
        /// VMCTRL1 (8.3.18, p180). 2 parameters:
        /// 1. bits 6:0 VMH: VCOMH = 2.7 V + VMH * 0.025 V
        /// 2. bits 6:0 VML: VCOML = -2.5 V + VML * 0.025 V, for VML up to 0x64
        VcomCtrl1 = 0xC5,
        /// VCOM control 2 (8.3.19, p182). 1 parameter: bit 7 nVM, 1 = use VMF
        /// rather than the offset programmed in NV memory; bits 6:0 VMF, which
        /// offsets both VMH and VML by VMF - 64 steps (0 means no offset).
        VcomCtrl2 = 0xC7,
        /// Power control A (8.4.1, p195). 5 parameters. The first three are fixed;
        /// 4. bits 2:0 REG_VD: core voltage
        /// 5. bits 2:0 VBC: DDVDH = 5.8 V - VBC * 0.1 V
        PowerCtrlA = 0xCB,
        /// Power control B (8.4.2, p196). 3 parameters. The first is fixed;
        /// 2. bit 6 PCEQ: power saving; bit 5 DRV_ena: stronger VCOM drive;
        ///    bits 4:3 power control: must be 0b11 for VGH and VGL to follow the
        ///    PowerCtrl2 table
        /// 3. bits 7:6 and 3 DRV_vml, bits 2:0 DRV_vmh: VCOM over drive width;
        ///    bit 4 DC_ena: discharge path for ESD protection
        PowerCtrlB = 0xCF,

        /// PGAMCTRL (8.3.24, p188). 15 parameters: grayscale voltage settings for
        /// positive polarity, from VP63 down to VP0.
        PositiveGammaCorrect = 0xE0,
        /// NGAMCTRL (8.3.25, p189). 15 parameters: grayscale voltage settings for
        /// negative polarity, from VN63 down to VN0.
        NegativeGammaCorrect = 0xE1,

        /// Driver timing control A, internal clock (8.4.3, p197). 3 parameters:
        /// 1. bit 0 NOW: gate driver non-overlap time, 1 = default + 1 unit
        /// 2. bit 4 EQ and bit 0 CR timing, each 0 = default - 1 unit, 1 = default
        /// 3. bits 1:0 PC: pre-charge timing, 0 = default - 2 units,
        ///    1 = default - 1 unit, 2 = default
        DriverTimingCtrlA = 0xE8,
        /// Driver timing control B (8.4.5, p199). 2 parameters:
        /// 1. gate driver equalise (EQ) times, 0 to 3 units each: bits 7:6
        ///    VG_SW_T4 (to GND), 5:4 VG_SW_T3 (to DDVDH), 3:2 VG_SW_T2 (to DDVDH),
        ///    1:0 VG_SW_T1 (to GND)
        /// 2. fixed at 0
        DriverTimingCtrlB = 0xEA,
        /// Power on sequence control (8.4.6, p200). 4 parameters:
        /// 1. charge pump soft start, bits 5:4 CP1 and 1:0 CP23: 0 = 3 frames,
        ///    1 = 2 frames, 2 = 1 frame, 3 = disabled
        /// 2. frame in which each supply is enabled (0 = 1st to 3 = 4th): bits 5:4
        ///    VCL, bits 1:0 DDVDH
        /// 3. likewise, bits 5:4 VGH, bits 1:0 VGL
        /// 4. bit 7 DDVDH_ENH: DDVDH enhance mode, only for designs with 8
        ///    external capacitors
        PowerOnSeqCtrl = 0xED,

        /// Enable 3G (8.4.7, p201). 1 parameter: bit 0 3G_enb, 1 = enable 3 gamma
        /// control. The datasheet shows bit 1 as always 1.
        Enable3GammaCtrl = 0xF2,
        /// Pump ratio control (8.4.8, p202). 1 parameter: bits 5:4 ratio,
        /// 2 = DDVDH is 2 x VCI, 3 = DDVDH is 3 x VCI.
        PumpRatioCtrl = 0xF7,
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

        // Start and end column, high byte first. With MV set the limit is 319.
        command_data(Command::ColumnAddrSet, &[c0[0], c0[1], c1[0], c1[1]]);
        // Start and end page (row), high byte first. With MV set the limit is 239.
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
        // Start writing at the top of the window; the pixels follow as data.
        command(Command::MemoryWrite);

        board::info::DISP_DC.high(); // data
        let pixels = (end_col - start_col + 1) * (end_row - start_row + 1);
        hal::spi::write1_wide_repeat(color, pixels);

        // End the memory write.
        command(Command::NoOp);
    }

    /// Resets and configures the controller, then clears the screen and draws a
    /// test pattern.
    ///
    /// The comments decode the values sent; see [`Command`] for the bit layouts.
    /// Commented-out calls are alternative values, decoded alongside.
    pub fn setup() {
        // Software reset, then the 5 ms wait the datasheet requires.
        command(Command::SwReset);
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 5_000 {}

        // 0x39, 0x2C, 0x00: fixed values
        // 0x34: REG_VD = 4, core voltage 1.6 V
        // 0x02: VBC = 2, DDVDH 5.6 V
        // These are all the reset defaults.
        command_data(Command::PowerCtrlA, &[0x39, 0x2C, 0x00, 0x34, 0x02]);

        // 0x00: fixed value
        // 0xC1: PCEQ = 1, power saving on; DRV_ena = 0, no extra VCOM drive;
        //       power control = 0. Do not set it to 3 (0xD9), which makes VGH/VGL
        //       follow the PowerCtrl2 table: with VCI at 3.3 V every setting there
        //       nominally exceeds the 28 V limit on VGH - VGL (8.3.17, p179).
        // 0x30: DC_ena = 1, ESD discharge path on; DRV_vml = 0; DRV_vmh = 0,
        //       over drive width 1 op_clk
        command_data(Command::PowerCtrlB, &[0x00, 0xC1, 0x30]);

        // 0x23: VRH = 0x23, GVDD 4.60 V (default 0x21, 4.50 V)
        // Alternative 0x1D: GVDD 4.30 V
        //command_data(Command::PowerCtrl1, &[0x1D]); // or 0x23 ???
        command_data(Command::PowerCtrl1, &[0x23]);

        // 0x10: BT = 0, DDVDH = 2 x VCI, VGH = 7 x VCI, VGL = -4 x VCI. VGH/VGL
        //       only follow this when PowerCtrlB power control is 3, which it is
        //       not. Bit 4 has no documented function.
        // Alternative 0x12: BT = 2, as above but VGH = 6 x VCI
        //command_data(Command::PowerCtrl2, &[0x12]); // or 0x10 ???
        command_data(Command::PowerCtrl2, &[0x10]);

        // 0x64: CP1 = 2, soft start for 1 frame; CP23 = 0, soft start for 3 frames
        // 0x03: VCL enabled in the 1st frame, DDVDH in the 4th
        // 0x12: VGH enabled in the 2nd frame, VGL in the 3rd
        // 0x81: DDVDH_ENH = 1, DDVDH enhance mode on
        command_data(Command::PowerOnSeqCtrl, &[0x64, 0x03, 0x12, 0x81]);

        // 0x20: ratio = 2, DDVDH = 2 x VCI
        command_data(Command::PumpRatioCtrl, &[0x20]);

        // 0x85: NOW = 1, gate non-overlap time default + 1 unit
        // 0x00: EQ = 0 and CR = 0, both default - 1 unit
        // 0x78: PC = 0, pre-charge default - 2 units
        // Alternative 0x79: PC = 1, pre-charge default - 1 unit
        //command_data(Command::DriverTimingCtrlA, &[0x85, 0x00, 0x79]); // 78 or 79 ???
        command_data(Command::DriverTimingCtrlA, &[0x85, 0x00, 0x78]);

        // 0x00: VG_SW_T1 to T4 = 0, all gate equalise times 0 units (default
        //       0x66)
        // 0x00: fixed value
        command_data(Command::DriverTimingCtrlB, &[0x00, 0x00]);

        // 0x3E: VCOMH 4.250 V (default 0x31, 3.925 V)
        // 0x28: VCOML -1.500 V (default 0x3C, -1.000 V)
        // Alternative 0x33, 0x3F: VCOMH 3.975 V, VCOML -0.925 V
        //command_data(Command::VcomCtrl1, &[0x33, 0x3F]); // or 3e,28
        command_data(Command::VcomCtrl1, &[0x3e, 0x28]);

        // 0x86: nVM = 1, use VMF; VMF = 6, lower VMH and VML by 58 steps
        //       (default 0xC0, no offset)
        // Alternative 0x92: lower them by 46 steps
        //command_data(Command::VcomCtrl2, &[0x92]); // or 86 ???
        command_data(Command::VcomCtrl2, &[0x86]);

        // 0x28: MV | BGR: swap rows/columns for the board's 320x240 landscape
        // bounds, and drive a BGR colour filter panel.
        // With MV set, MX (0x40) flips the image top to bottom and MY (0x80) flips it
        // left to right.
        command_data(Command::MemoryAccessCtrl, &[0x28]);

        // 0x55: DPI = DBI = 5, 16 bits per pixel (5-6-5) on both interfaces
        command_data(Command::PixelFormatSet, &[0x55]);

        // 0x00: DIVA = 0, oscillator not divided
        // 0x18: RTNA = 24 clocks per line, 79 Hz (default 0x1B, 70 Hz)
        // Alternative 0x12: 18 clocks per line, 106 Hz
        //command_data(Command::FrameRateCtrl, &[0x00, 0x12]); // or 18
        command_data(Command::FrameRateCtrl, &[0x00, 0x18]);

        // 0x08: PTG = 2, interval scan in the non-display area; PT = 0, source
        //       outputs V63/V0 and VCOM VCOML/VCOMH there in partial mode
        // 0x82: REV = 1, normally white panel; GS = 0, gates scan G1 to G320;
        //       SS = 0, sources shift S1 to S720; SM = 0, gates in sequence;
        //       ISC = 2, non-display area scanned every 5 frames
        // 0x27: NL = 0x27, drive 320 lines
        // 0x01: PCDIV = 1, external fosc = DOTCLK / 4
        // Alternative 0x0A, 0xA2: PT = 2, outputs at AGND; SS = 1, sources shift
        // S720 to S1. It omits the last two parameters.
        //command_data(Command::DisplayFunctionCtrl, &[0x0A, 0xA2]); // perhaps  0x08, 0x82, 0x27 ???
        command_data(Command::DisplayFunctionCtrl, &[0x08, 0x82, 0x27, 0x01]);

        // 0x00, 0x02: STS = 2, assert the TE output at scan line 2
        command_data(Command::SetTearScanline, &[0x00, 0x02]);

        // 0x02: 3G_enb = 0, 3 gamma control off; bit 1 is always 1 (the default)
        command_data(Command::Enable3GammaCtrl, &[0x02]);

        // 0x01: gamma curve 1 (gamma 2.2), the only one defined
        command_data(Command::GammaSet, &[0x01]);

        // Grayscale voltage settings for positive polarity, in order:
        //   VP63, VP62, VP61, VP59, VP57, VP50, VP43, VP27 (bits 7:4) | VP36 (3:0),
        //   VP20, VP13, VP6, VP4, VP2, VP1, VP0
        // The datasheet does not give the voltage for each setting.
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

        // Grayscale voltage settings for negative polarity, in order:
        //   VN63, VN62, VN61, VN59, VN57, VN50, VN43, VN36 (bits 7:4) | VN27 (3:0),
        //   VN20, VN13, VN6, VN4, VN2, VN1, VN0
        // The datasheet lists the 8th byte's halves in the opposite order to the
        // positive table.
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

        // Normal display mode (partial mode off); already the reset default.
        command(Command::NormalMode);

        // Leave sleep mode, then wait the 120 ms it takes to complete.
        command(Command::SleepOut);
        let now = hal::timer::current_time();
        while hal::timer::current_time().sub(now).as_u64() < 120_000 {}

        // Start showing frame memory on the panel.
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
