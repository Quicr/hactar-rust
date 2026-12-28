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
//! If the hardware random number generator does not work, these return an error until it does.

use super::{Task, TaskData};
use crate::clock::Clock;
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::timer;
use nstd::hmac_drbg::{self, HmacDrbg};
use nstd::log::{error, info};
use nstd::sha2::{Digest, Sha256};

/// Structure representing the random task.
pub struct RandomTask {}

/// How many hardware values are hashed to get 32 bytes of entropy. ST does not say how much
/// entropy a 32 bit value has. This is enough if there are at least 3 bits in each one.
const NUM_HARDWARE_VALUES: usize = 96;

/// Makes the output different from other uses of the same generator.
const PERSONALIZATION: &[u8; 9] = b"hactar ui";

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
    /// The hardware random number generator has not worked yet, so there is no seed.
    NotSeeded,
    /// The generator refused the request.
    Generator(hmac_drbg::Error),
}

pub struct Data {
    /// `None` until there is a seed.
    drbg: Option<HmacDrbg>,
    /// Whether the hardware random number generator failed the last time it was used.
    hardware_failed: bool,
    /// Used to get the time of events.
    clock: Clock,
    /// The number of events mixed in.
    #[cfg(test)]
    num_events: usize,
    /// The data of the last event mixed in.
    #[cfg(test)]
    last_event: [u8; EVENT_SIZE],
}

impl Data {
    /// Creates a new `Data` instance that is not seeded yet.
    pub const fn new() -> Self {
        Data {
            drbg: None,
            hardware_failed: false,
            clock: Clock::new(),
            #[cfg(test)]
            num_events: 0,
            #[cfg(test)]
            last_event: [0; EVENT_SIZE],
        }
    }

    /// Fills `out` with random bytes. On an error `out` is not changed, and must not be used as
    /// if it was random.
    pub fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
        let drbg = self.drbg.as_mut().ok_or(Error::NotSeeded)?;
        drbg.generate_to_slice(out, None).map_err(Error::Generator)
    }

    /// Returns a random 128 bit number.
    #[allow(dead_code)] // TODO - remove once a task uses this
    pub fn u128(&mut self) -> Result<u128, Error> {
        let mut bytes = [0; 16];
        self.fill(&mut bytes)?;
        Ok(u128::from_be_bytes(bytes))
    }

    /// Returns 32 bytes of entropy from the hardware, or `None` if it failed. This is used
    /// often, so it only logs when the hardware stops or starts working.
    fn hardware_entropy(&mut self, bsp: &mut bsp::BSP) -> Option<[u8; 32]> {
        let result = hardware_entropy(bsp);
        if result.is_err() != self.hardware_failed {
            self.hardware_failed = result.is_err();
            if self.hardware_failed {
                error!("Hardware random number generator failed");
            } else {
                info!("Hardware random number generator is working again");
            }
        }
        result.ok()
    }

    /// Mixes new entropy from the hardware into the generator.
    #[inline(never)]
    fn reseed(&mut self, bsp: &mut bsp::BSP) {
        let Some(entropy) = self.hardware_entropy(bsp) else {
            error!("Random hardware number generator reseed failed");
            return; // the generator is still good without it
        };
        if let Some(drbg) = self.drbg.as_mut() {
            if drbg.reseed(&entropy, None).is_err() {
                error!("Random number generator reseed failed");
            }
        }
    }

    /// Mixes an event into the generator, along with new entropy from the hardware.
    #[inline(never)]
    fn add_event(&mut self, event: &[u8; EVENT_SIZE], bsp: &mut bsp::BSP) {
        let entropy = self.hardware_entropy(bsp);
        let Some(drbg) = self.drbg.as_mut() else {
            return; // run will try to seed it again
        };

        // An event is too easy to guess to be the entropy of a reseed, so it goes in as the
        // additional data. If the hardware fails, the event is still mixed in, by a request for
        // no output.
        let result = match entropy {
            Some(entropy) => drbg.reseed(&entropy, Some(event)),
            None => drbg.generate_to_slice(&mut [], Some(event)),
        };
        if result.is_err() {
            error!("Random number generator reseed failed");
        }

        #[cfg(test)]
        {
            self.num_events += 1;
            self.last_event = *event;
        }
    }
}

/// Creates the random number generator, and seeds it from the hardware random number generator
/// and the extra random value in the EEPROM. Call this once, after `bsp.init`.
#[inline(never)]
pub fn init(bsp: &mut bsp::BSP, task_data: &mut TaskData) {
    let data = &mut task_data.random;
    let (Some(entropy), Some(nonce)) = (data.hardware_entropy(bsp), data.hardware_entropy(bsp))
    else {
        error!("Hardware random number generator reseed failed");
        return; // run will try again
    };

    // The extra random value never changes but adds to the entropy and helps
    // backstop a broken hardware random number generator
    let mut personalization = [0; PERSONALIZATION.len() + 16];
    personalization[..PERSONALIZATION.len()].copy_from_slice(PERSONALIZATION);
    match bsp.info.get_extra_random() {
        Ok(extra) => {
            personalization[PERSONALIZATION.len()..].copy_from_slice(&extra.to_be_bytes());
        }
        Err(_) => error!("Extra random value not available"),
    }

    match HmacDrbg::new(&entropy, &nonce, &personalization) {
        Ok(drbg) => data.drbg = Some(drbg),
        Err(_) => error!("Random number generator seed failed"),
    }
}

/// Returns 32 bytes of entropy, made by hashing many values from the hardware. They are
/// hashed one at a time to save stack.
#[inline(never)]
fn hardware_entropy(bsp: &mut bsp::BSP) -> Result<[u8; 32], bsp::random::Error> {
    let mut hasher = Sha256::new();
    for _ in 0..NUM_HARDWARE_VALUES {
        hasher.update(bsp.random.read()?.to_le_bytes());
    }
    Ok(hasher.finalize())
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
    let now = timer::current_time();
    data.clock.update(now);
    let time = data.clock.unix_us().unwrap_or(now.as_u64());
    data.add_event(&time.to_le_bytes(), bsp);
}

impl Task for RandomTask {
    /// Method to execute the random task.
    /// Reseeds the generator with new entropy from the hardware, or tries to seed it again if
    /// that has not worked yet.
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
        let known = || HmacDrbg::new(&[1; 48], &[], &[]).unwrap();
        task_data.random.drbg = Some(known());
        RandomTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        let mut expected = [0; 16];
        known().generate_to_slice(&mut expected, None).unwrap();
        assert_ne!(task_data.random.u128(), Ok(u128::from_be_bytes(expected)));

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_event_time() {
        const UNIX_MS: u64 = 1_715_789_109_123;
        let (mut sender, _): (mpsc::Sender<Msg>, mpsc::Receiver<Msg>) = mpsc::channel();
        let mut bsp = bsp::BSP::new();
        bsp.init();
        let mut task_data = TaskData::new();
        let mut metrics = Metrics::new();
        init(&mut bsp, &mut task_data);

        // Returns the time that was mixed in for a message, and the hardware timer before and
        // after it.
        let mut event_time = |msg: Msg| {
            let before = timer::current_time().as_u64();
            recv(&msg, &mut sender, &mut bsp, &mut task_data, &mut metrics);
            let after = timer::current_time().as_u64();
            let time = u64::from_le_bytes(task_data.random.last_event);
            (time, before, after)
        };

        // The hardware timer is used until the time is known. That includes the message with the
        // time, as what is in the message is not used.
        for msg in [
            Msg::Keyboard { key: 'a' },
            Msg::CurrentTime { unix_ms: UNIX_MS },
        ] {
            let (time, before, after) = event_time(msg);
            assert!((before..=after).contains(&time));
        }

        // then it is the real time, which is within a minute of when it was set
        for msg in EVENTS {
            let (time, ..) = event_time(msg);
            assert!((UNIX_MS * 1000..(UNIX_MS + 60_000) * 1000).contains(&time));
        }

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
        for (i, msg) in EVENTS.iter().enumerate() {
            task_mgr.data.random.drbg = Some(HmacDrbg::new(&[1; 48], &[], &[]).unwrap());
            let without_event = task_mgr.data.random.u128();
            task_mgr.data.random.drbg = Some(HmacDrbg::new(&[1; 48], &[], &[]).unwrap());

            task_mgr.sender.send(*msg);
            dispatch::process(receiver, &mut task_mgr);
            assert_eq!(task_mgr.data.random.num_events, i + 1);
            assert_ne!(task_mgr.data.random.u128(), without_event);
        }

        // other messages do not
        task_mgr.sender.send(Msg::BatteryLevel { percent: 50 });
        dispatch::process(receiver, &mut task_mgr);
        assert_eq!(task_mgr.data.random.num_events, EVENTS.len());

        // the last event set the clock
        let seconds = task_mgr.data.random.clock.unix_seconds();
        assert_eq!(seconds, Some(1_715_789_109));

        mpsc::init(); // clean up after test
    }
}
