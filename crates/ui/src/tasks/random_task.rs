//! The `random_task` module keeps the random number generator that the other tasks use.
//!
//! This is an HMAC_DRBG. `init` seeds it from the hardware random number generator and the
//! extra random value in the EEPROM. After that it is reseeded from the hardware each time the
//! task runs, and by each button press, key press and time update from the NET CPU. Only the time
//! of these is used, and not which button or key it was.
//!
//! To get random numbers, which can be used as keys, call [`Data::fill`] or [`Data::u128`] on
//! the data of this task:
//!
//! ```ignore
//! let mut key = [0u8; 32];
//! task_data.random.fill(&mut key)?;
//! ```
//!
//! These return an error if the generator has not been seeded. A failure of the hardware random
//! number generator panics.

use super::{Task, TaskData};
use crate::clock::Clock;
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::timer;
use nstd::hmac_drbg::HmacDrbg;

/// Structure representing the random task.
pub struct RandomTask {}

/// The size of the data from an event, which is the time when it happened.
const EVENT_SIZE: usize = 8;

/// Information about the random task.
const RANDOM_TASK_INFO: TaskInfo = TaskInfo {
    name: b"Random__",
    run_every_us: 400_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 1_500,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The generator has not been seeded.
    NotSeeded,
}

pub struct Data {
    /// `None` until there is a seed.
    drbg: Option<HmacDrbg>,
    /// Used to get the time of events.
    clock: Clock,
}

impl Data {
    /// Creates a new `Data` instance that is not seeded yet.
    pub const fn new() -> Self {
        Data {
            drbg: None,
            clock: Clock::new(),
        }
    }

    /// Fills `out` with random bytes. On an error `out` is not changed, and must not be used as
    /// if it was random.
    ///
    /// Panics if `out` is longer than [`nstd::hmac_drbg::MAX_REQUEST_SIZE`].
    pub fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
        let drbg = self.drbg.as_mut().ok_or(Error::NotSeeded)?;
        drbg.generate_to_slice(out, None);
        Ok(())
    }

    /// Returns a random 128 bit number.
    #[allow(dead_code)] // TODO - remove once a task uses this
    pub fn u128(&mut self) -> Result<u128, Error> {
        let mut bytes = [0; 16];
        self.fill(&mut bytes)?;
        Ok(u128::from_be_bytes(bytes))
    }

    /// Returns a random 64 bit number.
    #[allow(dead_code)] // TODO - remove once a task uses this
    pub fn u64(&mut self) -> Result<u128, Error> {
        let mut bytes = [0; 8];
        self.fill(&mut bytes)?;
        Ok(u64::from_be_bytes(bytes))
    }

    /// Mixes new entropy from the hardware into the generator.
    #[inline(never)]
    fn reseed(&mut self, bsp: &mut bsp::BSP) {
        let entropy = hardware_entropy(bsp);
        if let Some(drbg) = self.drbg.as_mut() {
            drbg.reseed(&entropy, None);
        }
    }

    /// Mixes an event into the generator, along with new entropy from the hardware.
    #[inline(never)]
    fn add_event(&mut self, event: &[u8; EVENT_SIZE], bsp: &mut bsp::BSP) {
        let Some(drbg) = self.drbg.as_mut() else {
            return; // run will try to seed it again
        };

        // An event is too easy to guess to be the entropy of a reseed, so it goes in as the
        // additional data.
        drbg.reseed(&hardware_entropy(bsp), Some(event));
    }
}

/// Creates the random number generator, and seeds it from the hardware random number generator
/// and the extra random value in the EEPROM. Call this once, after `bsp.init`.
///
/// Panics if the board has an EEPROM and the device ID or the extra value can not be read from it.
#[inline(never)]
pub fn init(bsp: &mut bsp::BSP, task_data: &mut TaskData) {
    let entropy = hardware_entropy(bsp);
    let nonce = hardware_entropy(bsp); // need at least 16 bytes

    // get device id from info
    let device_id = match bsp.info.get_device_id() {
        Ok(id) => id.to_be_bytes(),
        Err(_) if bsp::board::info::HAS_I2C1 => panic!("Device ID not available"),
        Err(_) => [0; 4], // this board has no EEPROM to keep it in
    };

    task_data.random.drbg = Some(HmacDrbg::new(&entropy, &nonce, &device_id));

    // The extra random value never changes but adds to the entropy and helps
    // backstop a broken hardware random number generator
    let config_entropy = match bsp.info.get_extra_random() {
        Ok(extra) => extra.to_be_bytes(),
        Err(_) if bsp::board::info::HAS_I2C1 => panic!("Extra random value not available"),
        Err(_) => [0; 16],
    };
    // update entropy
    task_data
        .random
        .drbg
        .as_mut()
        .unwrap()
        .add_entropy(&config_entropy);
}

/// Returns 32 bytes straight from the hardware random number generator. They have less than 256
/// bits of entropy if the hardware values are not fully random.
#[inline(never)]
fn hardware_entropy(bsp: &mut bsp::BSP) -> [u8; 32] {
    let mut words = [0; 8];
    bsp.random.fill(&mut words);

    let mut bytes = [0; 32];
    for (chunk, word) in bytes.chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// Handles a message from the dispatcher, by using the time when it happened to reseed the
/// generator. Nothing about what the message was is used.
pub fn recv(
    msg: &Msg,
    _sender: &mut crate::mpsc::Sender<Msg>,
    bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    match msg {
        Msg::PttButton(_)
        | Msg::AiButton(_)
        | Msg::VolUpButton(_)
        | Msg::VolDownButton(_)
        | Msg::Keyboard { .. }
        | Msg::CurrentTime { .. } => {}
        _ => return,
    }

    // The time is in microseconds since 1970. Until NET has sent the time, it is the time on the
    // hardware timer.
    let data = &mut task_data.random;
    let timer_now = timer::current_time();
    data.clock.update(timer_now);
    let now = data.clock.unix_us().unwrap_or(timer_now.as_u64());
    data.add_event(&now.to_le_bytes(), bsp);

    // Do this last. The time that this message happened is then from the clock, which counts
    // microseconds, and is not just the time in the message, which others may know.
    if let Msg::CurrentTime { unix_ms } = msg {
        data.clock.set(*unix_ms, timer_now);
    }
}

impl Task for RandomTask {
    /// Method to execute the random task.
    /// Reseeds the generator with new entropy from the hardware, or seeds it if it has not been.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        // The clock has to be updated at least once an hour.
        task_data.random.clock.update(timer::current_time());

        if task_data.random.drbg.is_none() {
            init(bsp, task_data);
        } else {
            task_data.random.reseed(bsp);
        }
    }

    /// Returns the information about the random task.
    fn info(&self) -> &'static TaskInfo {
        &RANDOM_TASK_INFO
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::mpsc;
    use crate::{dispatch, tasks};

    const EVENTS: [Msg; 6] = [
        Msg::PttButton(true),
        Msg::AiButton(true),
        Msg::VolUpButton(true),
        Msg::VolDownButton(true),
        Msg::Keyboard { key: 'a' },
        Msg::CurrentTime {
            unix_ms: 1_715_789_109_123,
        },
    ];

    #[test]
    fn test_init() {
        let mut bsp = bsp::BSP::new();
        bsp.init();
        let mut task_data = TaskData::new();

        // no random numbers without a seed
        let mut out = [7; 40];
        assert_eq!(task_data.random.fill(&mut out), Err(Error::NotSeeded));
        assert_eq!(out, [7; 40]);
        assert_eq!(task_data.random.u128(), Err(Error::NotSeeded));

        init(&mut bsp, &mut task_data);
        assert_eq!(task_data.random.fill(&mut out), Ok(()));
        assert_ne!(out, [7; 40]);
        assert_ne!(task_data.random.u128(), task_data.random.u128());
    }

    #[test]
    fn test_run() {
        let (mut sender, _): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        bsp.init();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();

        // an event before there is a seed is ignored
        recv(
            &EVENTS[0],
            &mut sender,
            &mut bsp,
            &mut task_data,
            &mut metrics,
        );
        assert_eq!(task_data.random.u128(), Err(Error::NotSeeded));

        RandomTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        assert!(task_data.random.u128().is_ok());

        // with a seed it is reseeded, so a known one gives different output
        let known = || HmacDrbg::new(&[1; 48], &[], &[]);
        task_data.random.drbg = Some(known());
        RandomTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        let mut expected = [0; 16];
        known().generate_to_slice(&mut expected, None);
        assert_ne!(task_data.random.u128(), Ok(u128::from_be_bytes(expected)));

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_dispatch_reseeds() {
        let (mut sender, receiver): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        bsp.init();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        init(&mut bsp, &mut task_data);

        let mut task_mgr = tasks::TaskMgr::new(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        for msg in EVENTS {
            task_mgr.data.random.drbg = Some(HmacDrbg::new(&[1; 48], &[], &[]));
            let without_event = task_mgr.data.random.u128();
            task_mgr.data.random.drbg = Some(HmacDrbg::new(&[1; 48], &[], &[]));

            task_mgr.sender.send(msg);
            dispatch::process(receiver, &mut task_mgr);
            assert_ne!(task_mgr.data.random.u128(), without_event);
        }

        // the last event set the clock
        let seconds = task_mgr.data.random.clock.unix_seconds();
        assert_eq!(seconds, Some(1_715_789_109));

        // other messages do not
        let known = || HmacDrbg::new(&[1; 48], &[], &[]);
        task_mgr.data.random.drbg = Some(known());
        task_mgr.sender.send(Msg::BatteryLevel { percent: 50 });
        dispatch::process(receiver, &mut task_mgr);
        let mut expected = [0; 16];
        known().generate_to_slice(&mut expected, None);
        assert_eq!(
            task_mgr.data.random.u128(),
            Ok(u128::from_be_bytes(expected))
        );

        mpsc::init(); // clean up after test
    }
}
