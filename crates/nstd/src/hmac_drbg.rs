//! HMAC_DRBG with SHA-256 (NIST SP 800-90A Rev. 1, section 10.1.2).
//!
//! This makes any number of random bytes from a small secret seed. The output
//! is only as unpredictable as the seed, so the seed has to come from a real
//! source of randomness such as a hardware random number generator.
//!
//! ```
//! use nstd::hmac_drbg::HmacDrbg;
//!
//! # fn main() -> Result<(), nstd::hmac_drbg::Error> {
//! // Use hardware randomness here, not constants.
//! let entropy = [1; 32];
//! let nonce = [2; 16];
//!
//! let mut drbg = HmacDrbg::new(&entropy, &nonce, b"my application")?;
//!
//! let mut key = [0; 32];
//! drbg.generate_to_slice(&mut key, None)?;
//! # Ok(())
//! # }
//! ```
//!
//! The security strength is 256 bits if the entropy input has at least 256
//! bits of entropy. The length of the seed is checked, but there is no way to
//! check how random it is. If the source gives less than 8 bits of entropy per
//! byte, pass in more bytes, as any length is accepted.
//!
//! The state is not wiped from memory when the generator is dropped.

use crate::hmac::{Hmac, KeyInit, Mac};
use crate::sha2::Sha256;

/// The fewest bytes of entropy input, for a security strength of 256 bits.
pub const MIN_ENTROPY_SIZE: usize = 32;

/// The fewest bytes of entropy input and nonce together. The nonce needs half
/// the security strength.
pub const MIN_SEED_SIZE: usize = 48;

/// The most bytes that one request can return.
pub const MAX_REQUEST_SIZE: usize = 1 << 16;

/// The most requests between reseeds.
pub const RESEED_INTERVAL: u64 = 1 << 48;

/// The size of the output of HMAC-SHA-256 in bytes.
const OUT_SIZE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The entropy input, or it and the nonce together, is too short.
    SeedTooShort,
    /// More than [`MAX_REQUEST_SIZE`] bytes were asked for at once.
    RequestTooLarge,
    /// [`HmacDrbg::reseed`] has to be called before getting more output.
    ReseedRequired,
}

/// A random bit generator. Deliberately not `Clone`, as two copies would
/// return the same output.
///
/// More entropy can be added at any time with [`reseed`](Self::reseed). It is
/// mixed into the current state and does not replace it, so the entropy that
/// is already there is kept:
///
/// ```
/// use nstd::hmac_drbg::HmacDrbg;
///
/// # fn main() -> Result<(), nstd::hmac_drbg::Error> {
/// // Use hardware randomness for all of these, not constants.
/// let entropy = [1; 32];
/// let nonce = [2; 16];
/// let more_entropy = [3; 32];
///
/// let mut drbg = HmacDrbg::new(&entropy, &nonce, b"my application")?;
/// let mut key = [0; 32];
/// drbg.generate_to_slice(&mut key, None)?;
///
/// // Later, for example before making an important key.
/// drbg.reseed(&more_entropy, None)?;
/// drbg.generate_to_slice(&mut key, None)?;
/// # Ok(())
/// # }
/// ```
///
/// Each reseed needs at least [`MIN_ENTROPY_SIZE`] bytes. To mix in something
/// shorter or less random, such as the time of an event, pass it as the
/// `additional` data of [`generate_to_slice`](Self::generate_to_slice).
pub struct HmacDrbg {
    k: [u8; OUT_SIZE],
    v: [u8; OUT_SIZE],
    /// One more than the number of requests since the last seeding.
    reseed_counter: u64,
}

impl HmacDrbg {
    /// Create a generator.
    ///
    /// `entropy` is the secret seed. `nonce` must not repeat, and can also
    /// come from the entropy source. It can be empty if `entropy` has at least
    /// [`MIN_SEED_SIZE`] bytes. `personalization` makes this generator differ
    /// from others, for example a serial number. It does not have to be secret
    /// and can be empty.
    pub fn new(entropy: &[u8], nonce: &[u8], personalization: &[u8]) -> Result<Self, Error> {
        if entropy.len() < MIN_ENTROPY_SIZE
            || entropy.len().saturating_add(nonce.len()) < MIN_SEED_SIZE
        {
            return Err(Error::SeedTooShort);
        }
        let mut drbg = HmacDrbg {
            k: [0x00; OUT_SIZE],
            v: [0x01; OUT_SIZE],
            reseed_counter: 1,
        };
        drbg.update(&[entropy, nonce, personalization]);
        Ok(drbg)
    }

    /// Mix in new entropy, so that someone who learned the old state can not
    /// predict later output. `additional` is optional extra data to mix in.
    pub fn reseed(&mut self, entropy: &[u8], additional: Option<&[u8]>) -> Result<(), Error> {
        if entropy.len() < MIN_ENTROPY_SIZE {
            return Err(Error::SeedTooShort);
        }
        self.update(&[entropy, additional.unwrap_or(&[])]);
        self.reseed_counter = 1;
        Ok(())
    }

    /// Fill `out` with random bytes. `additional` is optional extra data to
    /// mix into the state first. On an error `out` is not changed.
    pub fn generate_to_slice(
        &mut self,
        out: &mut [u8],
        additional: Option<&[u8]>,
    ) -> Result<(), Error> {
        if out.len() > MAX_REQUEST_SIZE {
            return Err(Error::RequestTooLarge);
        }
        if self.reseed_counter > RESEED_INTERVAL {
            return Err(Error::ReseedRequired);
        }

        let additional = additional.unwrap_or(&[]);
        if !additional.is_empty() {
            self.update(&[additional]);
        }

        for chunk in out.chunks_mut(OUT_SIZE) {
            self.v = hmac(&self.k, &self.v, &[], &[]);
            chunk.copy_from_slice(&self.v[..chunk.len()]);
        }

        // Replace the key, so that the state does not give away this output.
        self.update(&[additional]);
        self.reseed_counter += 1;
        Ok(())
    }

    /// Mix the concatenation of `data` into the state. This is HMAC_DRBG_Update
    /// in SP 800-90A.
    fn update(&mut self, data: &[&[u8]]) {
        self.update_round(0x00, data);
        if data.iter().any(|part| !part.is_empty()) {
            self.update_round(0x01, data);
        }
    }

    fn update_round(&mut self, round: u8, data: &[&[u8]]) {
        self.k = hmac(&self.k, &self.v, &[round], data);
        self.v = hmac(&self.k, &self.v, &[], &[]);
    }
}

/// Return the HMAC of `v`, `round` and `data` joined together. This is not inlined
/// so that the stack it needs is not used more than once at a time.
#[inline(never)]
fn hmac(k: &[u8; OUT_SIZE], v: &[u8; OUT_SIZE], round: &[u8], data: &[&[u8]]) -> [u8; OUT_SIZE] {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(k) else {
        unreachable!() // every key length is allowed
    };
    mac.update(v);
    mac.update(round);
    for part in data {
        mac.update(part);
    }
    mac.finalize().into_bytes()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn unhex(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    fn new_drbg() -> HmacDrbg {
        HmacDrbg::new(&[1; 32], &[2; 16], b"").unwrap()
    }

    // The nist tests are from the HMAC_DRBG.rsp files in the CAVP test vectors
    // drbgtestvectors.zip, using the [SHA-256] sections. Each makes two requests
    // and the files only give the output of the second.

    #[test]
    fn nist_no_reseed() {
        let mut drbg = HmacDrbg::new(
            &unhex("5d3286bc53a258a53ba781e2c4dcd79a790e43bbe0e89fb3eed39086be34174b"),
            &unhex("c5422294b7318952ace7055ab7570abf"),
            &unhex("2dba094d008e150d51c4135bb2f03dcde9cbf3468a12908a1b025c120c985b9d"),
        )
        .unwrap();
        let mut out = [0; 128];
        drbg.generate_to_slice(
            &mut out,
            Some(&unhex(
                "793a7ef8f6f0482beac542bb785c10f8b7b406a4de92667ab168ecc2cf7573c6",
            )),
        )
        .unwrap();
        drbg.generate_to_slice(
            &mut out,
            Some(&unhex(
                "2238cdb4e23d629fe0c2a83dd8d5144ce1a6229ef41dabe2a99ff722e510b530",
            )),
        )
        .unwrap();
        assert_eq!(
            out[..],
            unhex(concat!(
                "d04678198ae7e1aeb435b45291458ffde0891560748b43330eaf866b5a6385e7",
                "4c6fa5a5a44bdb284d436e98d244018d6acedcdfa2e9f499d8089e4db86ae89a",
                "6ab2d19cb705e2f048f97fb597f04106a1fa6a1416ad3d859118e079a0c319eb",
                "95686f4cbcce3b5101c7a0b010ef029c4ef6d06cdfac97efb9773891688c37cf"
            ))
        );
    }

    #[test]
    fn nist_reseed() {
        let mut drbg = HmacDrbg::new(
            &unhex("cdb0d9117cc6dbc9ef9dcb06a97579841d72dc18b2d46a1cb61e314012bdf416"),
            &unhex("d0c0d01d156016d0eb6b7e9c7c3c8da8"),
            &unhex("6f0fb9eab3f9ea7ab0a719bfa879bf0aaed683307fda0c6d73ce018b6e34faaa"),
        )
        .unwrap();
        drbg.reseed(
            &unhex("8ec6f7d5a8e2e88f43986f70b86e050d07c84b931bcf18e601c5a3eee3064c82"),
            Some(&unhex(
                "1ab4ca9014fa98a55938316de8ba5a68c629b0741bdd058c4d70c91cda5099b3",
            )),
        )
        .unwrap();
        let mut out = [0; 128];
        drbg.generate_to_slice(
            &mut out,
            Some(&unhex(
                "16e2d0721b58d839a122852abd3bf2c942a31c84d82fca74211871880d7162ff",
            )),
        )
        .unwrap();
        drbg.generate_to_slice(
            &mut out,
            Some(&unhex(
                "53686f042a7b087d5d2eca0d2a96de131f275ed7151189f7ca52deaa78b79fb2",
            )),
        )
        .unwrap();
        assert_eq!(
            out[..],
            unhex(concat!(
                "dda04a2ca7b8147af1548f5d086591ca4fd951a345ce52b3cd49d47e84aa31a1",
                "83e31fbc42a1ff1d95afec7143c8008c97bc2a9c091df0a763848391f68cb4a3",
                "66ad89857ac725a53b303ddea767be8dc5f605b1b95f6d24c9f06be65a973a08",
                "9320b3cc42569dcfd4b92b62a993785b0301b3fc452445656fce22664827b88f"
            ))
        );
    }

    #[test]
    fn output_lengths() {
        // A short request gives the start of what a long one would.
        let mut long = [0; 100];
        new_drbg().generate_to_slice(&mut long, None).unwrap();
        for len in 0..long.len() {
            let mut short = vec![0; len];
            new_drbg().generate_to_slice(&mut short, None).unwrap();
            assert_eq!(short, long[..len]);
        }
    }

    #[test]
    fn output_changes() {
        let mut drbg = new_drbg();
        let mut a = [0; 32];
        let mut b = [0; 32];
        drbg.generate_to_slice(&mut a, None).unwrap();
        drbg.generate_to_slice(&mut b, None).unwrap();
        assert_ne!(a, b);

        // Empty additional data is the same as none, and other data is not.
        new_drbg().generate_to_slice(&mut b, Some(b"")).unwrap();
        assert_eq!(a, b);
        new_drbg().generate_to_slice(&mut b, Some(b"x")).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn seed_too_short() {
        let is_short = |entropy: usize, nonce: usize| {
            let result = HmacDrbg::new(&vec![1; entropy], &vec![2; nonce], b"");
            result.err() == Some(Error::SeedTooShort)
        };
        assert!(is_short(31, 100));
        assert!(is_short(32, 15));
        assert!(!is_short(32, 16));
        assert!(is_short(47, 0));
        assert!(!is_short(48, 0));

        let mut drbg = new_drbg();
        assert_eq!(drbg.reseed(&[1; 31], None), Err(Error::SeedTooShort));
        assert_eq!(drbg.reseed(&[1; 32], None), Ok(()));
    }

    #[test]
    fn request_too_large() {
        let mut out = vec![0; MAX_REQUEST_SIZE + 1];
        let mut drbg = new_drbg();
        assert_eq!(
            drbg.generate_to_slice(&mut out, None),
            Err(Error::RequestTooLarge)
        );
        assert!(out.iter().all(|b| *b == 0));
        assert_eq!(drbg.generate_to_slice(&mut out[1..], None), Ok(()));
    }

    #[test]
    fn reseed_required() {
        let mut out = [0; 16];
        let mut drbg = new_drbg();
        drbg.reseed_counter = RESEED_INTERVAL;
        assert_eq!(drbg.generate_to_slice(&mut out, None), Ok(()));
        out = [0; 16];
        assert_eq!(
            drbg.generate_to_slice(&mut out, None),
            Err(Error::ReseedRequired)
        );
        assert_eq!(out, [0; 16]);
        drbg.reseed(&[3; 32], None).unwrap();
        assert_eq!(drbg.generate_to_slice(&mut out, None), Ok(()));
    }
}
