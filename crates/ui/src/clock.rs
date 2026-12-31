///! This module contains a clock that keeps the real time.

use hal::timer::MicroSeconds;

/// The seconds from 1900, where NTP time starts, to 1970.
const NTP_TO_UNIX_SECONDS: u64 = 2_208_988_800;

/// Keeps the real time. NET sends the time about once a minute, and in between this counts on
/// with the hardware timer.
pub struct Clock {
    last_update: MicroSeconds,
    /// Microseconds since 1970, or `None` if NET has not sent the time yet.
    unix_us: Option<u64>,
}

impl Clock {
    /// Creates a clock that does not know the time yet.
    pub const fn new() -> Self {
        Clock {
            last_update: MicroSeconds(0),
            unix_us: None,
        }
    }

    /// Sets the time to the one from NET. One that is too big to be real is ignored.
    pub fn set(&mut self, unix_ms: u64, now: MicroSeconds) {
        if let Some(unix_us) = unix_ms.checked_mul(1000) {
            self.unix_us = Some(unix_us);
            self.last_update = now;
        }
    }

    /// Call this at least once an hour, as the hardware timer wraps around every hour.
    pub fn update(&mut self, now: MicroSeconds) {
        let elapsed = now.sub(self.last_update).as_u64();
        self.unix_us = self.unix_us.map(|time| time.saturating_add(elapsed));
        self.last_update = now;
    }

    /// The time in microseconds since 1970.
    #[allow(dead_code)] // TODO - remove once something uses this
    pub fn unix_us(&self) -> Option<u64> {
        self.unix_us
    }

    /// The time in milliseconds since 1970.
    pub fn unix_ms(&self) -> Option<u64> {
        self.unix_us.map(|time| time / 1000)
    }

    /// The time in seconds since 1970.
    pub fn unix_seconds(&self) -> Option<u64> {
        self.unix_us.map(|time| time / 1_000_000)
    }

    /// The NTP time in minutes, so since 1900.
    pub fn ntp_minutes(&self) -> Option<u64> {
        self.unix_seconds()
            .map(|seconds| (seconds + NTP_TO_UNIX_SECONDS) / 60)
    }
}
