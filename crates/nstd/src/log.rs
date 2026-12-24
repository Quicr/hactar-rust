//! Small logging facility with an API like the `log` crate.
//!
//! ```
//! use nstd::log::{self, Level, info, warn};
//!
//! fn sink(_level: Level, line: &[u8]) {
//!     // send `line` to a UART, stdout, ...
//! #   let _ = line;
//! }
//!
//! log::init(sink, Level::Info);
//! info!("stack usage {} of {} bytes", 512, 4096);
//! warn!("temperature {}", -5i8);
//! ```
//!
//! # Format strings
//!
//! `{}` is replaced by the next argument, which can be any integer type up to
//! 64 bits, or text as bytes, either fixed size such as `*b"Render"` or a slice
//! such as `&buf[..len]`. `{:4}` pads a number with spaces on the left to at
//! least 4 characters; text is never padded. `{{` and `}}` print a literal
//! brace. Nothing else is supported.
//! The format string is checked at compile time, so a wrong number of
//! arguments does not build:
//!
//! ```compile_fail
//! nstd::log::info!("{} {}", 1);
//! ```
//!
//! and neither does an unsupported placeholder:
//!
//! ```compile_fail
//! nstd::log::info!("{:x}", 1);
//! ```
//!
//! # Output
//!
//! Each message becomes one line, such as `INFO  message`, passed to the
//! sink in a single call. There is no line ending; a sink that needs one has to
//! add it. Lines longer than [`MAX_LINE`] bytes are cut short
//! and end in `...`. Messages logged before [`init`] are dropped.
//!
//! # Levels
//!
//! Messages less severe than the level given to [`init`] or [`set_max_level`]
//! are skipped without evaluating their arguments. In release builds `debug!`
//! and `trace!` are removed at compile time, see [`STATIC_MAX_LEVEL`].
//!
//! # Interrupts
//!
//! The logger holds no lock and calls the sink directly in the caller's
//! context. If the sink can not cope with being interrupted by itself, do not
//! log from interrupt handlers.

use core::sync::atomic::{AtomicPtr, AtomicU8, Ordering};

pub use crate::{debug, error, info, trace, warn};

/// Longest line passed to the sink, including the level.
pub const MAX_LINE: usize = 128;

/// Messages less severe than this are removed at compile time.
pub const STATIC_MAX_LEVEL: Level = if cfg!(debug_assertions) {
    Level::Trace
} else {
    Level::Info
};

/// Severity of a message, most severe first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    Error = 1,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    /// Text at the start of the line, padded so that messages line up.
    const fn prefix(self) -> &'static str {
        match self {
            Level::Error => "ERROR ",
            Level::Warn => "WARN  ",
            Level::Info => "INFO  ",
            Level::Debug => "DEBUG ",
            Level::Trace => "TRACE ",
        }
    }
}

/// Function that outputs one complete line, which has no line ending.
pub type Sink = fn(Level, &[u8]);

// Only plain loads and stores are used on these, as the Cortex-M0 has no
// atomic read-modify-write.
static SINK: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());
static MAX_LEVEL: AtomicU8 = AtomicU8::new(0); // 0 is below every level: all off

/// Start logging messages of `max_level` and more severe to `sink`.
pub fn init(sink: Sink, max_level: Level) {
    SINK.store(sink as *mut (), Ordering::Release);
    set_max_level(max_level);
}

/// Change which messages are logged.
pub fn set_max_level(max_level: Level) {
    MAX_LEVEL.store(max_level as u8, Ordering::Release);
}

/// Whether a message of this level would currently be logged.
#[inline(always)]
pub fn enabled(level: Level) -> bool {
    // The first test is constant in the macros, so it removes the whole call.
    level as u8 <= STATIC_MAX_LEVEL as u8 && level as u8 <= MAX_LEVEL.load(Ordering::Acquire)
}

/// An argument, with integers widened so that one formatter handles them all.
#[doc(hidden)]
#[derive(Copy, Clone)]
pub enum Arg<'a> {
    Int { negative: bool, magnitude: u64 },
    Text(&'a [u8]),
}

/// Types that can be printed with `{}`.
pub trait ToArg {
    #[doc(hidden)]
    fn to_arg(&self) -> Arg<'_>;
}

impl<const N: usize> ToArg for [u8; N] {
    #[inline]
    fn to_arg(&self) -> Arg<'_> {
        Arg::Text(self)
    }
}

impl ToArg for &[u8] {
    #[inline]
    fn to_arg(&self) -> Arg<'_> {
        Arg::Text(self)
    }
}

macro_rules! impl_to_arg {
    ($negative:expr, $magnitude:expr, $($t:ty)*) => {$(
        impl ToArg for $t {
            #[inline]
            fn to_arg(&self) -> Arg<'_> {
                Arg::Int {
                    negative: $negative(*self as i64),
                    magnitude: $magnitude(*self as i64),
                }
            }
        }
    )*};
}

// Casting to i64 and back to u64 keeps every bit, so this is also right for
// u64 values above i64::MAX.
impl_to_arg!(|_| false, |v| v as u64, u8 u16 u32 u64 usize);
impl_to_arg!(|v| v < 0, i64::unsigned_abs, i8 i16 i32 i64 isize);

/// Parse the rest of a placeholder, where `i` is the index just after its `{`.
/// Returns its width (0 if not given) and the index just after its `}`, or
/// `None` if it is not one of the supported forms.
const fn parse_placeholder(b: &[u8], mut i: usize) -> Option<(usize, usize)> {
    let mut width = 0;
    if i < b.len() && b[i] == b':' {
        i += 1;
        // Widths can not start with 0, as {:04} means something else in std.
        if i < b.len() && b[i] == b'0' {
            return None;
        }
        let first = i;
        while i < b.len() && b[i].is_ascii_digit() {
            width = width * 10 + (b[i] - b'0') as usize;
            i += 1;
        }
        if i == first {
            return None;
        }
    }
    if i < b.len() && b[i] == b'}' {
        Some((width, i + 1))
    } else {
        None
    }
}

/// Count the placeholders in a format string. Used at compile time, where a
/// panic is reported as a build error.
#[doc(hidden)]
pub const fn count_placeholders(fmt: &str) -> usize {
    let b = fmt.as_bytes();
    let mut count = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'{' && b[i] != b'}' {
            i += 1;
            continue;
        }
        assert!(
            i + 1 < b.len(),
            "unmatched brace in format string, double it to print one"
        );
        if b[i + 1] == b[i] {
            i += 2; // {{ or }}
        } else if b[i] == b'}' {
            panic!("unmatched closing brace in format string, double it to print one");
        } else if let Some((_, next)) = parse_placeholder(b, i + 1) {
            count += 1;
            i = next;
        } else {
            panic!("only {{}} and a width like {{:4}} are supported in format strings");
        }
    }
    count
}

/// Fixed size line that remembers whether anything did not fit.
struct Line {
    buf: [u8; MAX_LINE],
    len: usize,
    truncated: bool,
}

impl Line {
    const ELLIPSIS: &'static [u8] = b"...";

    fn new() -> Self {
        Line {
            buf: [0; MAX_LINE],
            len: 0,
            truncated: false,
        }
    }

    fn push(&mut self, byte: u8) {
        if self.len < MAX_LINE {
            self.buf[self.len] = byte;
            self.len += 1;
        } else {
            self.truncated = true;
        }
    }

    fn push_all(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.push(*b);
        }
    }

    fn push_arg(&mut self, arg: Arg, width: usize) {
        let (negative, mut rest) = match arg {
            Arg::Text(text) => return self.push_all(text),
            Arg::Int {
                negative,
                magnitude,
            } => (negative, magnitude),
        };

        let mut digits = [0u8; 21]; // u64::MAX has 20 digits, plus a sign
        let mut start = digits.len();
        loop {
            // 64-bit division is slow on these CPUs, so only use it to split
            // off 9 digits at a time and do the rest in 32 bits.
            let (mut chunk, more) = if rest > u32::MAX as u64 {
                let chunk = (rest % 1_000_000_000) as u32;
                rest /= 1_000_000_000;
                (chunk, true)
            } else {
                (rest as u32, false)
            };
            let mut n = 0;
            // A chunk with more digits to its left keeps its leading zeros.
            while n == 0 || chunk > 0 || (more && n < 9) {
                start -= 1;
                digits[start] = b'0' + (chunk % 10) as u8;
                chunk /= 10;
                n += 1;
            }
            if !more {
                break;
            }
        }
        if negative {
            start -= 1;
            digits[start] = b'-';
        }

        let number = &digits[start..];
        for _ in number.len()..width {
            self.push(b' ');
        }
        self.push_all(number);
    }

    fn finish(&mut self) -> &[u8] {
        if self.truncated {
            self.buf[MAX_LINE - Self::ELLIPSIS.len()..].copy_from_slice(Self::ELLIPSIS);
        }
        &self.buf[..self.len]
    }
}

fn format(line: &mut Line, level: Level, fmt: &str, args: &[Arg]) {
    line.push_all(level.prefix().as_bytes());
    let mut args = args.iter();
    let b = fmt.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // The macros checked the format string, so any brace that does not
        // start a placeholder is one of a pair.
        if b[i] == b'{'
            && let Some((width, next)) = parse_placeholder(b, i + 1)
        {
            if let Some(arg) = args.next() {
                line.push_arg(*arg, width);
            }
            i = next;
        } else {
            line.push(b[i]);
            i += if b[i] == b'{' || b[i] == b'}' { 2 } else { 1 };
        }
    }
}

/// Format a message and pass it to the sink. Use the macros instead.
#[doc(hidden)]
#[inline(never)]
pub fn write(level: Level, fmt: &str, args: &[Arg]) {
    let sink = SINK.load(Ordering::Acquire);
    if sink.is_null() {
        return;
    }
    // SAFETY: the only non-null value ever stored is a `Sink`, in `init`.
    let sink = unsafe { core::mem::transmute::<*mut (), Sink>(sink) };

    let mut line = Line::new();
    format(&mut line, level, fmt, args);
    sink(level, line.finish());
}

#[doc(hidden)]
#[macro_export]
macro_rules! __log {
    ($level:expr, $fmt:literal $(, $arg:expr)* $(,)?) => {{
        const {
            assert!(
                $crate::log::count_placeholders($fmt)
                    == <[&str]>::len(&[$(::core::stringify!($arg)),*]),
                "number of placeholders in format string does not match number of arguments"
            )
        };
        if $crate::log::enabled($level) {
            $crate::log::write($level, $fmt, &[$($crate::log::ToArg::to_arg(&{ $arg })),*]);
        }
    }};
}

/// Log something that went wrong. See [`log`](crate::log).
#[macro_export]
macro_rules! error {
    ($($t:tt)+) => { $crate::__log!($crate::log::Level::Error, $($t)+) };
}

/// Log something suspicious. See [`log`](crate::log).
#[macro_export]
macro_rules! warn {
    ($($t:tt)+) => { $crate::__log!($crate::log::Level::Warn, $($t)+) };
}

/// Log normal progress. See [`log`](crate::log).
#[macro_export]
macro_rules! info {
    ($($t:tt)+) => { $crate::__log!($crate::log::Level::Info, $($t)+) };
}

/// Log debugging detail, debug builds only. See [`log`](crate::log).
#[macro_export]
macro_rules! debug {
    ($($t:tt)+) => { $crate::__log!($crate::log::Level::Debug, $($t)+) };
}

/// Log very fine detail, debug builds only. See [`log`](crate::log).
#[macro_export]
macro_rules! trace {
    ($($t:tt)+) => { $crate::__log!($crate::log::Level::Trace, $($t)+) };
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::String;
    use std::sync::Mutex;
    use std::vec::Vec;

    fn line(fmt: &str, args: &[Arg]) -> String {
        assert_eq!(count_placeholders(fmt), args.len());
        let mut line = Line::new();
        format(&mut line, Level::Info, fmt, args);
        String::from_utf8(line.finish().to_vec()).unwrap()
    }

    /// The text printed for one integer.
    fn number(v: impl ToArg) -> String {
        let l = line("{}", &[v.to_arg()]);
        String::from(&l["INFO  ".len()..])
    }

    #[test]
    fn integers_match_std() {
        macro_rules! check {
            ($($t:ty)*) => {$(
                for v in [<$t>::MIN, <$t>::MAX, 0, 1, 9, 10, 99, 100] {
                    assert_eq!(number(v), std::format!("{}", v));
                }
            )*};
        }
        check!(u8 u16 u32 u64 usize i8 i16 i32 i64 isize);
        assert_eq!(number(-1i8), "-1");
    }

    #[test]
    fn integers_around_chunk_boundaries() {
        let mut p = 1u64;
        for _ in 0..20 {
            for v in [p - 1, p, p + 1, p.wrapping_mul(7)] {
                assert_eq!(number(v), std::format!("{}", v));
            }
            p = p.wrapping_mul(10);
        }
        for v in [u32::MAX as u64, u32::MAX as u64 + 1, 5_000_000_000] {
            assert_eq!(number(v), std::format!("{}", v));
        }
    }

    #[test]
    fn slices() {
        let buf = *b"abcdef";
        assert_eq!(line("<{}>", &[(&buf[..3]).to_arg()]), "INFO  <abc>");
        assert_eq!(line("<{}>", &[(&buf[..0]).to_arg()]), "INFO  <>");
    }

    #[test]
    fn format_strings() {
        assert_eq!(line("", &[]), "INFO  ");
        assert_eq!(line("plain", &[]), "INFO  plain");
        assert_eq!(
            line("a={} b={}.", &[1u8.to_arg(), (-2i32).to_arg()]),
            "INFO  a=1 b=-2."
        );
        assert_eq!(line("{}{}", &[1u8.to_arg(), 2u8.to_arg()]), "INFO  12");
        assert_eq!(line("{{}} {{{}}}", &[7u8.to_arg()]), "INFO  {} {7}");
    }

    #[test]
    fn width_and_text() {
        for (fmt, v, expected) in [
            ("[{:1}]", 42, "[42]"),
            ("[{:2}]", 42, "[42]"),
            ("[{:4}]", 42, "[  42]"),
            ("[{:4}]", -42, "[ -42]"),
            ("[{:12}]", 0, "[           0]"),
            ("{{{:3}}}", 7, "{  7}"),
        ] {
            let l = line(fmt, &[v.to_arg()]);
            assert_eq!(l, std::format!("INFO  {expected}"));
        }
        assert_eq!(number(i64::MIN), std::format!("{}", i64::MIN));
        assert_eq!(
            line("Task {}: {:3}", &[b"Render__".to_arg(), 5u8.to_arg()]),
            "INFO  Task Render__:   5"
        );
    }

    #[test]
    fn rejects_unsupported_placeholders() {
        for bad in ["{x}", "{:}", "{:04}", "{:x}", "{:4", "{:4x}", "{ }"] {
            let result = std::panic::catch_unwind(|| count_placeholders(bad));
            assert!(result.is_err(), "{bad} was accepted");
        }
    }

    #[test]
    fn long_lines_are_truncated() {
        let room = MAX_LINE - "INFO  ".len();

        let fits = "x".repeat(room);
        assert_eq!(line(&fits, &[]), std::format!("INFO  {fits}"));

        let cut = std::format!("INFO  {}...", "x".repeat(room - 3));
        assert_eq!(cut.len(), MAX_LINE);
        assert_eq!(line(&"x".repeat(room + 1), &[]), cut);
        assert_eq!(line(&"x".repeat(room * 3), &[]), cut);

        // A number that straddles the end.
        let fmt = std::format!("{}{{}}", "x".repeat(room - 3));
        assert_eq!(line(&fmt, &[123456u32.to_arg()]), cut);
    }

    #[test]
    #[should_panic(expected = "unmatched brace")]
    fn rejects_trailing_brace() {
        count_placeholders("oops {");
    }

    #[test]
    #[should_panic(expected = "unmatched closing brace")]
    fn rejects_lone_closing_brace() {
        count_placeholders("oops } here");
    }

    // The sink and level are global, so everything using them is in one test.
    #[test]
    fn macros_filter_and_reach_sink() {
        static LINES: Mutex<Vec<(Level, String)>> = Mutex::new(Vec::new());
        fn sink(level: Level, line: &[u8]) {
            let line = String::from_utf8(line.to_vec()).unwrap();
            LINES.lock().unwrap().push((level, line));
        }
        fn take() -> Vec<(Level, String)> {
            std::mem::take(&mut *LINES.lock().unwrap())
        }

        error!("before init");
        assert!(take().is_empty());

        init(sink, Level::Info);
        let count: usize = 3;
        error!("e {}", count);
        warn!("w {} {}", -5, 1u64 << 40,);
        info!("i");
        let mut evaluated = false;
        debug!("d {}", {
            evaluated = true;
            1
        });
        trace!("t");
        assert!(!evaluated);
        assert_eq!(
            take(),
            [
                (Level::Error, String::from("ERROR e 3")),
                (Level::Warn, String::from("WARN  w -5 1099511627776")),
                (Level::Info, String::from("INFO  i")),
            ]
        );

        set_max_level(Level::Trace);
        debug!("d");
        trace!("t");
        let expected = if cfg!(debug_assertions) { 2 } else { 0 };
        assert_eq!(take().len(), expected);

        set_max_level(Level::Error);
        warn!("w");
        error!("e");
        assert_eq!(take().len(), 1);
    }
}
