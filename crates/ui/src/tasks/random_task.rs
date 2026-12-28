//! The `random_task` module keeps the random number generator that the other tasks use.
//!
//! This is an HMAC_DRBG. `init` seeds it from the hardware random number generator and the
//! extra random value in the EEPROM. After that, each button press, key press and time update
//! from the NET CPU reseeds it.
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
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use hal::timer::{self, MicroSeconds};
use nstd::hmac_drbg::{self, HmacDrbg};
use nstd::log::{error, info, warn};
use nstd::sha2::{Digest, Sha256};

/// Structure representing the random task.
pub struct RandomTask {}

/// How many hardware values are hashed to get 32 bytes of entropy. ST does not say how much
/// entropy a 32 bit value has. This is enough if there are at least 3 bits in each one.
const NUM_HARDWARE_VALUES: usize = 96;

/// Makes the output different from other uses of the same generator.
const PERSONALIZATION: &[u8; 9] = b"hactar ui";

/// The size of the data from an event: what it was, its value, and when it happened.
const EVENT_SIZE: usize = 17;

/// Information about the random task.
const RANDOM_TASK_INFO: TaskInfo = TaskInfo {
    name: b"Random__",
    run_every_us: 1_000_000,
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
    /// The number of events mixed in.
    #[cfg(test)]
    num_events: usize,
}

impl Data {
    /// Creates a new `Data` instance that is not seeded yet.
    pub const fn new() -> Self {
        Data {
            drbg: None,
            #[cfg(test)]
            num_events: 0,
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

    /// Mixes an event into the generator, along with new entropy from the hardware.
    #[inline(never)]
    fn add_event(&mut self, event: &[u8; EVENT_SIZE], bsp: &mut bsp::BSP) {
        let Some(drbg) = self.drbg.as_mut() else {
            return; // run will try to seed it again
        };

        // An event is too easy to guess to be the entropy of a reseed, so it goes in as the
        // additional data. If the hardware fails, the event is still mixed in, by a request for
        // no output.
        let result = match hardware_entropy(bsp) {
            Ok(entropy) => drbg.reseed(&entropy, Some(event)),
            Err(_) => {
                warn!("Hardware random number generator failed, only using event");
                drbg.generate_to_slice(&mut [], Some(event))
            }
        };
        if result.is_err() {
            error!("Random number generator reseed failed");
        }

        #[cfg(test)]
        {
            self.num_events += 1;
        }
    }
}

/// Creates the random number generator, and seeds it from the hardware random number generator
/// and the extra random value in the EEPROM. Call this once, after `bsp.init`.
#[inline(never)]
pub fn init(bsp: &mut bsp::BSP, task_data: &mut TaskData) {
    let (Ok(entropy), Ok(nonce)) = (hardware_entropy(bsp), hardware_entropy(bsp)) else {
        error!("Hardware random number generator failed, no random numbers");
        return;
    };

    // The extra random value never changes but adds to the entropy and helps
    // backstop a broken hardware random number generator
    let mut personalization = [0; PERSONALIZATION.len() + 16];
    personalization[..PERSONALIZATION.len()].copy_from_slice(PERSONALIZATION);
    match bsp.info.get_extra_random() {
        Ok(extra) => {
            personalization[PERSONALIZATION.len()..].copy_from_slice(&extra.to_be_bytes());
        }
        Err(_) => info!("Extra random value not available"),
    }

    match HmacDrbg::new(&entropy, &nonce, &personalization) {
        Ok(drbg) => task_data.random.drbg = Some(drbg),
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

/// Returns the data to mix in for a message, or `None` if the message is not used.
fn event_data(msg: &Msg, now: MicroSeconds) -> Option<[u8; EVENT_SIZE]> {
    let (kind, value) = match msg {
        Msg::PttButton(pressed) => (1, u64::from(*pressed)),
        Msg::AiButton(pressed) => (2, u64::from(*pressed)),
        Msg::VolUpButton(pressed) => (3, u64::from(*pressed)),
        Msg::VolDownButton(pressed) => (4, u64::from(*pressed)),
        Msg::Keyboard { key } => (5, u64::from(*key)),
        Msg::CurrentTime { unix_ms } => (6, *unix_ms),
        _ => return None,
    };
    let mut event = [0; EVENT_SIZE];
    event[0] = kind;
    event[1..9].copy_from_slice(&value.to_le_bytes());
    event[9..].copy_from_slice(&now.as_u64().to_le_bytes());
    Some(event)
}

/// Handles a message from the dispatcher, by using it to reseed the generator.
pub fn recv(
    msg: &Msg,
    _sender: &mut crate::mpsc::Sender<Msg>,
    bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    if let Some(event) = event_data(msg, timer::current_time()) {
        task_data.random.add_event(&event, bsp);
    }
}

impl Task for RandomTask {
    /// Method to execute the random task.
    /// Tries to seed the generator again if that has not worked yet.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        if task_data.random.drbg.is_none() {
            init(bsp, task_data);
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
    fn test_run_seeds_once() {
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

        // with a seed it is left alone, so a known one still gives the same output
        let known = || HmacDrbg::new(&[1; 48], &[], &[]).unwrap();
        task_data.random.drbg = Some(known());
        RandomTask {}.run(&mut sender, &mut bsp, &mut task_data, &mut metrics);
        let mut expected = [0; 16];
        known().generate_to_slice(&mut expected, None).unwrap();
        assert_eq!(task_data.random.u128(), Ok(u128::from_be_bytes(expected)));

        mpsc::init(); // clean up after test
    }

    #[test]
    fn test_event_data() {
        // every message, value and time gives different data
        let now = MicroSeconds(1000);
        for (i, a) in EVENTS.iter().enumerate() {
            assert_ne!(event_data(a, now), event_data(a, MicroSeconds(1001)));
            for b in &EVENTS[..i] {
                assert_ne!(event_data(a, now), event_data(b, now));
            }
        }
        assert_ne!(
            event_data(&Msg::PttButton(true), now),
            event_data(&Msg::PttButton(false), now)
        );
        assert_ne!(
            event_data(&Msg::Keyboard { key: 'a' }, now),
            event_data(&Msg::Keyboard { key: 'b' }, now)
        );

        assert_eq!(event_data(&Msg::MgmtPing, now), None);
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

        mpsc::init(); // clean up after test
    }
}
