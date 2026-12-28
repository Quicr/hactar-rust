//! HMAC-SHA-256 (FIPS 198-1, RFC 2104), with the same API as the `hmac` crate.
//!
//! Code written for `hmac` works by changing `use hmac::...` to
//! `use nstd::hmac::...`:
//!
//! ```
//! use nstd::hmac::{Hmac, KeyInit, Mac};
//! use nstd::sha2::Sha256;
//!
//! type HmacSha256 = Hmac<Sha256>;
//!
//! let mut mac = HmacSha256::new_from_slice(b"my key").unwrap();
//! mac.update(b"message");
//! let tag = mac.finalize().into_bytes();
//!
//! // Check a tag that was received. This takes the same time wherever the
//! // first wrong byte is, so use it and not `==` on the bytes.
//! let mut mac = HmacSha256::new_from_slice(b"my key").unwrap();
//! mac.update(b"message");
//! assert!(mac.verify_slice(&tag).is_ok());
//! ```
//!
//! The differences from `hmac` are:
//!
//! * a tag is a plain `[u8; 32]`, not the array type `hmac` uses
//! * only [`Sha256`] can be used as the hash
//! * there are no methods that reset. Clone the MAC before finishing it
//!   instead, which also saves processing the key again.
//!
//! Keys are not wiped from memory when a MAC is dropped.

use crate::sha2::{Digest, Sha256};

/// The block size of SHA-256 in bytes.
const BLOCK_SIZE: usize = 64;

/// The size of a tag in bytes.
const TAG_SIZE: usize = 32;

/// The key can not be used. HMAC takes keys of any length, so this never
/// happens. It is here to match the `hmac` crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidLength;

/// The tag is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacError;

/// Creating a MAC from a key.
pub trait KeyInit: Sized {
    /// Create a MAC with a key of any length.
    fn new_from_slice(key: &[u8]) -> Result<Self, InvalidLength>;
}

/// A message authentication code.
pub trait Mac: Sized {
    /// Add `data` to the message. Can be called any number of times.
    fn update(&mut self, data: &[u8]);

    /// Add `data` to the message, and return the MAC.
    #[must_use]
    fn chain_update(mut self, data: impl AsRef<[u8]>) -> Self {
        self.update(data.as_ref());
        self
    }

    /// Return the tag of the message.
    fn finalize(self) -> CtOutput;

    /// Check that `tag` is the whole tag of the message.
    fn verify_slice(self, tag: &[u8]) -> Result<(), MacError> {
        let expected = self.finalize().into_bytes();
        if constant_time_eq(&expected, tag) {
            Ok(())
        } else {
            Err(MacError)
        }
    }
}

/// A tag. Comparing two of these takes the same time wherever they differ.
#[derive(Clone)]
pub struct CtOutput([u8; TAG_SIZE]);

impl CtOutput {
    /// Return the bytes of the tag. Do not use `==` on them to check a tag.
    pub fn into_bytes(self) -> [u8; TAG_SIZE] {
        self.0
    }
}

impl PartialEq for CtOutput {
    fn eq(&self, other: &Self) -> bool {
        constant_time_eq(&self.0, &other.0)
    }
}

impl Eq for CtOutput {}

/// HMAC using the hash `D`, which has to be [`Sha256`].
#[derive(Clone)]
pub struct Hmac<D> {
    /// The hash of the inner padded key and the message so far.
    inner: D,
    /// The hash of the outer padded key.
    outer: D,
}

impl KeyInit for Hmac<Sha256> {
    fn new_from_slice(key: &[u8]) -> Result<Self, InvalidLength> {
        let mut block = [0; BLOCK_SIZE];
        if key.len() > BLOCK_SIZE {
            block[..TAG_SIZE].copy_from_slice(&Sha256::digest(key));
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        // Change the block in place, as copies of it would use a lot of stack.
        let mut mac = Hmac {
            inner: Sha256::new(),
            outer: Sha256::new(),
        };
        block.iter_mut().for_each(|b| *b ^= 0x36);
        mac.inner.update(&block);
        block.iter_mut().for_each(|b| *b ^= 0x36 ^ 0x5c);
        mac.outer.update(&block);
        Ok(mac)
    }
}

impl Mac for Hmac<Sha256> {
    fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    fn finalize(self) -> CtOutput {
        CtOutput(self.outer.chain_update(self.inner.finalize()).finalize())
    }
}

/// Compare without stopping at the first difference, so that the time taken
/// does not tell an attacker how much of a guess was right.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut difference = 0;
    for (x, y) in a.iter().zip(b) {
        // black_box keeps the compiler from adding an early exit.
        difference = core::hint::black_box(difference | (x ^ y));
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    type HmacSha256 = Hmac<Sha256>;

    fn tag(key: &[u8], data: &[u8]) -> [u8; 32] {
        let mac = HmacSha256::new_from_slice(key).unwrap();
        mac.chain_update(data).finalize().into_bytes()
    }

    #[test]
    fn rfc4231() {
        assert_eq!(
            tag(&[0x0b; 20], b"Hi There"),
            [
                0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b,
                0xf1, 0x2b, 0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c,
                0x2e, 0x32, 0xcf, 0xf7
            ]
        );
        assert_eq!(
            tag(b"Jefe", b"what do ya want for nothing?"),
            [
                0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e, 0x6a, 0x04, 0x24, 0x26, 0x08, 0x95,
                0x75, 0xc7, 0x5a, 0x00, 0x3f, 0x08, 0x9d, 0x27, 0x39, 0x83, 0x9d, 0xec, 0x58, 0xb9,
                0x64, 0xec, 0x38, 0x43
            ]
        );
        assert_eq!(
            tag(&[0xaa; 20], &[0xdd; 50]),
            [
                0x77, 0x3e, 0xa9, 0x1e, 0x36, 0x80, 0x0e, 0x46, 0x85, 0x4d, 0xb8, 0xeb, 0xd0, 0x91,
                0x81, 0xa7, 0x29, 0x59, 0x09, 0x8b, 0x3e, 0xf8, 0xc1, 0x22, 0xd9, 0x63, 0x55, 0x14,
                0xce, 0xd5, 0x65, 0xfe
            ]
        );
        assert_eq!(
            tag(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            [
                0x60, 0xe4, 0x31, 0x59, 0x1e, 0xe0, 0xb6, 0x7f, 0x0d, 0x8a, 0x26, 0xaa, 0xcb, 0xf5,
                0xb7, 0x7f, 0x8e, 0x0b, 0xc6, 0x21, 0x37, 0x28, 0xc5, 0x14, 0x05, 0x46, 0x04, 0x0f,
                0x0e, 0xe3, 0x7f, 0x54
            ]
        );
    }

    #[test]
    fn key_lengths() {
        // The tags of keys of 0 to 130 bytes, hashed. This covers keys shorter
        // than, equal to and longer than a block. The expected value is from
        // Python's hmac module.
        let mut key = [0; 130];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = i as u8;
        }
        let mut all = Sha256::new();
        for len in 0..=key.len() {
            all.update(tag(&key[..len], b"message"));
        }
        assert_eq!(
            all.finalize(),
            [
                0x75, 0xad, 0x1d, 0xc3, 0xfc, 0xb5, 0xa1, 0x53, 0x5e, 0x8a, 0x57, 0xae, 0x72, 0x04,
                0x2c, 0x5e, 0xb8, 0x08, 0x97, 0xd0, 0x9d, 0xc9, 0x11, 0x60, 0x56, 0xac, 0x15, 0x7d,
                0xd2, 0x19, 0x44, 0x8b
            ]
        );
    }

    #[test]
    fn update_in_pieces() {
        let mut mac = HmacSha256::new_from_slice(b"key").unwrap();
        mac.update(b"mes");
        mac.update(b"");
        let start = mac.clone();
        mac.update(b"sage");
        assert_eq!(mac.finalize().into_bytes(), tag(b"key", b"message"));

        // The clone was not changed by finishing the original.
        let other = start.chain_update("s").finalize().into_bytes();
        assert_eq!(other, tag(b"key", b"mess"));
    }

    #[test]
    fn verify() {
        let mac = HmacSha256::new_from_slice(b"key").unwrap();
        let mac = mac.chain_update(b"message");
        let good = tag(b"key", b"message");
        assert_eq!(mac.clone().verify_slice(&good), Ok(()));
        assert!(mac.clone().finalize() == CtOutput(good));

        for i in 0..good.len() {
            let mut bad = good;
            bad[i] ^= 1;
            assert_eq!(mac.clone().verify_slice(&bad), Err(MacError));
            assert!(mac.clone().finalize() != CtOutput(bad));
        }
        assert_eq!(mac.clone().verify_slice(&good[..31]), Err(MacError));
        assert_eq!(mac.verify_slice(&[]), Err(MacError));
    }
}
