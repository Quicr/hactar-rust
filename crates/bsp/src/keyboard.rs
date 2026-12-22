//! # Keyboard Module
//!
//! This module provides functionality for interacting and retrieving key presses.
//!
//!
//! The keyboard is interfaced using a matrix of rows and columns.
//!
//! - **Keyboard Columns**: These are configured as output pins with a default state of low (pulled low). There are 5 columns.
//! - **Keyboard Rows**: These are configured as input pins with a default state of low (pulled down). There are 7 rows.
//!
//! To scan, each column is driven high in turn and the rows are read. A row that reads
//! high means the key at that (column, row) is pressed.
//!
//! ## Functions
//!
//! - `new`: Creates a new instance of the `Keyboard` struct.
//! - `init`: Initializes the keyboard interface.
//! - `get_key`: Scans the keyboard and retrieves the key that has been pressed.
//!

extern crate hal;

#[cfg(feature = "std")]
extern crate std;

use crate::board;
use hal::gpio;

const Q10_COLS: usize = 5;
const Q10_ROWS: usize = 7;

const COL_PINS: [gpio::Pin; Q10_COLS] = [
    board::info::KBD_COL1,
    board::info::KBD_COL2,
    board::info::KBD_COL3,
    board::info::KBD_COL4,
    board::info::KBD_COL5,
];

const ROW_PINS: [gpio::Pin; Q10_ROWS] = [
    board::info::KBD_ROW1,
    board::info::KBD_ROW2,
    board::info::KBD_ROW3,
    board::info::KBD_ROW4,
    board::info::KBD_ROW5,
    board::info::KBD_ROW6,
    board::info::KBD_ROW7,
];

/// Number of busy-wait iterations after switching columns before reading the rows.
/// This lets the newly driven column settle and lets the previous column's rows
/// discharge through the row pull-downs.
const SETTLE_SPINS: u32 = 200; // TODO check on scope 

/// Marks that no (non-modifier) key is pressed.
const NO_KEY: u8 = 0xFF;

/// One scan of the whole matrix.
#[derive(Copy, Clone, PartialEq, Eq)]
struct Scan {
    /// Index (`col * Q10_ROWS + row`) of the first non-modifier key pressed, or `NO_KEY`.
    key: u8,
    sym: bool,
    shift: bool,
}

const EMPTY_SCAN: Scan = Scan {
    key: NO_KEY,
    sym: false,
    shift: false,
};

pub struct Keyboard {
    /// Result of the previous scan, used for debounce.
    prev_scan: Scan,
    /// Key index already reported for the current press, so a held key is sent only once.
    reported_key: u8,
}

impl crate::keyboard::Keyboard {
    #[inline(never)]
    pub fn new() -> Self {
        crate::keyboard::Keyboard {
            prev_scan: EMPTY_SCAN,
            reported_key: NO_KEY,
        }
    }

    #[inline(never)]
    pub fn init(&mut self) {
        if !board::info::HAS_KBD {
            return;
        }

        for col in COL_PINS.iter() {
            col.output_push_pull(); // starts low
        }

        for row in ROW_PINS.iter() {
            row.input_pulldown();
        }
    }

    /// Scans the keyboard and gets the key that has been pressed. This will return just one key
    /// at a time, and a key that is held down is only returned once.
    ///
    /// A key must read the same on two consecutive calls to be accepted, so when called
    /// every 10 ms this gives about 20 ms of debounce.
    ///
    /// The SYM key selects the symbol map. Letters are lower case unless SHIFT is held.
    /// The SYM, ALT and SHIFT keys are modifiers and are never returned on their own.
    ///
    /// # Returns
    /// A `u8` representing the key pressed. Returns 0 if no key has been pressed.
    pub fn get_key(&mut self) -> u8 {
        if !board::info::HAS_KBD {
            return 0;
        }

        let scan = Self::scan();
        let stable = scan == self.prev_scan;
        self.prev_scan = scan;

        if !stable {
            return 0;
        }

        if scan.key == NO_KEY {
            // all keys released
            self.reported_key = NO_KEY;
            return 0;
        }

        if scan.key == self.reported_key {
            // still holding the key that was already reported
            return 0;
        }
        self.reported_key = scan.key;

        let col = scan.key as usize / Q10_ROWS;
        let row = scan.key as usize % Q10_ROWS;
        Self::map_key(col, row, scan.sym, scan.shift)
    }

    /// Drives each column high in turn and reads the rows.
    fn scan() -> Scan {
        let mut result = EMPTY_SCAN;

        for (col, col_pin) in COL_PINS.iter().enumerate() {
            col_pin.high();
            Self::settle();

            for (row, row_pin) in ROW_PINS.iter().enumerate() {
                if !row_pin.read() {
                    continue;
                }
                match BASE_CHAR_MAP[col][row] {
                    SYM => result.sym = true,
                    SHF => result.shift = true,
                    ALT => {}
                    _ => {
                        if result.key == NO_KEY {
                            result.key = (col * Q10_ROWS + row) as u8;
                        }
                    }
                }
            }

            col_pin.low();
        }

        // let the last column's rows discharge before the next scan
        Self::settle();

        result
    }

    #[inline(never)]
    fn settle() {
        for _ in 0..SETTLE_SPINS {
            core::hint::spin_loop();
        }
    }

    fn map_key(col: usize, row: usize, sym: bool, shift: bool) -> u8 {
        let key = if sym {
            SYMB_CHAR_MAP[col][row]
        } else {
            BASE_CHAR_MAP[col][row]
        };

        if !shift && key.is_ascii_uppercase() {
            key.to_ascii_lowercase()
        } else {
            key
        }
    }
}

const SYM: u8 = 1; // Replace with the actual byte value
const ALT: u8 = 2; // Replace with the actual byte value
const MIC: u8 = 3; // Replace with the actual byte value
const SHF: u8 = 4; // Replace with the actual byte value
const DLR: u8 = 5; // Replace with the actual byte value
const SPK: u8 = 6; // Replace with the actual byte value
const BAK: u8 = 0x08; // Replace with the actual byte value
const ENT: u8 = 0x0D; // Replace with the actual byte value
const SPC: u8 = b' '; // 32

const BASE_CHAR_MAP: [[u8; Q10_ROWS]; Q10_COLS] = [
    [b'Q', b'W', SYM, b'A', ALT, SPC, MIC],    // col1
    [b'E', b'S', b'D', b'P', b'X', b'Z', SHF], // col2
    [b'R', b'G', b'T', SHF, b'V', b'C', b'F'], // col3
    [b'U', b'H', b'Y', ENT, b'B', b'N', b'J'], // col4
    [b'O', b'L', b'I', BAK, DLR, b'M', b'K'],  // col5
];

const SYMB_CHAR_MAP: [[u8; Q10_ROWS]; Q10_COLS] = [
    [b'#', b'1', SYM, b'*', ALT, SPC, b'0'],   // col1
    [b'2', b'4', b'5', b'@', b'8', b'7', SHF], // col2
    [b'3', b'/', b'(', SHF, b'?', b'9', b'6'], // col3
    [b'_', b':', b')', ENT, b'!', b',', b';'], // col4
    [b'+', b'"', b'-', BAK, SPK, b'.', b'\''], // col5
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_key() {
        assert_eq!(Keyboard::map_key(0, 0, false, false), b'q');
        assert_eq!(Keyboard::map_key(0, 0, false, true), b'Q');
        assert_eq!(Keyboard::map_key(0, 0, true, false), b'#');
        assert_eq!(Keyboard::map_key(3, 3, false, false), ENT);
        assert_eq!(Keyboard::map_key(4, 3, true, true), BAK);
    }
}
