//! SHA-256 (FIPS 180-4), with the same API as the `sha2` crate.
//!
//! Code written for `sha2` works by changing `use sha2::...` to
//! `use nstd::sha2::...`:
//!
//! ```
//! use nstd::sha2::{Digest, Sha256};
//!
//! // All at once
//! let hash = Sha256::digest(b"hello");
//!
//! // Or in pieces
//! let mut hasher = Sha256::new();
//! hasher.update(b"hel");
//! hasher.update(b"lo");
//! assert_eq!(hasher.finalize(), hash);
//! ```
//!
//! The differences from `sha2` are:
//!
//! * the hash is a plain `[u8; 32]`, not the array type `sha2` uses
//! * only SHA-256 is provided
//! * [`Digest`] is a trait of this module, so [`Sha256`] can not be passed to
//!   code that needs the `sha2` one, such as the `hmac` crate
//!
//! The time taken depends on the length of the data but not on its contents.
//! The state is not wiped from memory when a hasher is dropped.

/// The size of the blocks that SHA-256 works on, in bytes.
const BLOCK_SIZE: usize = 64;

/// Where the message length goes in the last block.
const LENGTH_OFFSET: usize = BLOCK_SIZE - 8;

/// The initial hash value from FIPS 180-4 section 5.3.3.
const INITIAL_STATE: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// The round constants from FIPS 180-4 section 4.2.2.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// A hash function. The methods are the ones of the `sha2` crate's `Digest`.
pub trait Digest: Default {
    /// The hash, as an array of bytes.
    type Output;

    /// Create a hasher.
    fn new() -> Self {
        Self::default()
    }

    /// Create a hasher that has already processed `data`.
    fn new_with_prefix(data: impl AsRef<[u8]>) -> Self {
        Self::new().chain_update(data)
    }

    /// Add `data` to what is hashed. Can be called any number of times.
    fn update(&mut self, data: impl AsRef<[u8]>);

    /// Add `data` to what is hashed, and return the hasher.
    #[must_use]
    fn chain_update(mut self, data: impl AsRef<[u8]>) -> Self {
        self.update(data);
        self
    }

    /// Return the hash of all the data.
    fn finalize(self) -> Self::Output;

    /// Write the hash of all the data to `out`.
    fn finalize_into(self, out: &mut Self::Output) {
        *out = self.finalize();
    }

    /// Return the hash of all the data, and reset the hasher.
    fn finalize_reset(&mut self) -> Self::Output {
        core::mem::take(self).finalize()
    }

    /// Write the hash of all the data to `out`, and reset the hasher.
    fn finalize_into_reset(&mut self, out: &mut Self::Output) {
        *out = self.finalize_reset();
    }

    /// Forget all the data added so far.
    fn reset(&mut self) {
        *self = Self::new();
    }

    /// The size of the hash in bytes.
    fn output_size() -> usize {
        core::mem::size_of::<Self::Output>()
    }

    /// Return the hash of `data`.
    fn digest(data: impl AsRef<[u8]>) -> Self::Output {
        Self::new_with_prefix(data).finalize()
    }
}

/// A SHA-256 hasher. Use it through the [`Digest`] trait.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    /// Data waiting for a whole block. The first `len % BLOCK_SIZE` bytes are
    /// in use.
    block: [u8; BLOCK_SIZE],
    /// Number of bytes added so far.
    len: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256 {
            state: INITIAL_STATE,
            block: [0; BLOCK_SIZE],
            len: 0,
        }
    }
}

impl Digest for Sha256 {
    type Output = [u8; 32];

    fn update(&mut self, data: impl AsRef<[u8]>) {
        let mut data = data.as_ref();
        while !data.is_empty() {
            let used = (self.len % BLOCK_SIZE as u64) as usize;
            let n = data.len().min(BLOCK_SIZE - used);
            self.block[used..used + n].copy_from_slice(&data[..n]);
            self.len += n as u64;
            data = &data[n..];
            if used + n == BLOCK_SIZE {
                compress(&mut self.state, &self.block);
            }
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        // The padding is a 1 bit, then zeros, then the length in bits.
        let used = (self.len % BLOCK_SIZE as u64) as usize;
        self.block[used] = 0x80;
        self.block[used + 1..].fill(0);
        if used >= LENGTH_OFFSET {
            // No room for the length, so it goes in a block of its own.
            compress(&mut self.state, &self.block);
            self.block.fill(0);
        }
        self.block[LENGTH_OFFSET..].copy_from_slice(&(self.len * 8).to_be_bytes());
        compress(&mut self.state, &self.block);

        let mut out = [0; 32];
        for (bytes, word) in out.chunks_exact_mut(4).zip(self.state.iter()) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

/// Add one block to the state, as in FIPS 180-4 section 6.2.2.
fn compress(state: &mut [u32; 8], block: &[u8; BLOCK_SIZE]) {
    // The message schedule, kept as a rolling window of 16 words to save stack.
    let mut w = [0u32; 16];
    for (word, b) in w.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        if i >= 16 {
            let x = w[(i + 1) % 16];
            let y = w[(i + 14) % 16];
            let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[i % 16] = w[i % 16]
                .wrapping_add(s0)
                .wrapping_add(w[(i + 9) % 16])
                .wrapping_add(s1);
        }
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i % 16]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }

    for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *s = s.wrapping_add(v);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::format;
    use std::string::String;
    use std::vec::Vec;

    fn hex(hash: [u8; 32]) -> String {
        hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// 300 bytes, long enough to cover every padding case several times.
    fn test_data() -> Vec<u8> {
        (0..300).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn nist_examples() {
        assert_eq!(
            hex(Sha256::digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(Sha256::digest(
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn every_length() {
        // The hash of the hashes of the first 0 to 300 bytes of the test data.
        // The expected value is from Python's hashlib.
        let data = test_data();
        let mut all = Sha256::new();
        for len in 0..=data.len() {
            all.update(Sha256::digest(&data[..len]));
        }
        assert_eq!(
            hex(all.finalize()),
            "b90e35153500e9a471591550ee25a954527c6b4448afff95f7949a2ca93300ce"
        );
    }

    #[test]
    fn update_in_pieces() {
        let data = test_data();
        for size in [1, 7, 63, 64, 65, 128] {
            let mut hasher = Sha256::new();
            for piece in data.chunks(size) {
                hasher.update(piece);
                hasher.update([]);
            }
            assert_eq!(hasher.finalize(), Sha256::digest(&data));
        }
    }

    #[test]
    fn other_methods() {
        let abc = Sha256::digest(b"abc");
        assert_eq!(Sha256::output_size(), 32);
        assert_eq!(
            Sha256::new_with_prefix("ab").chain_update("c").finalize(),
            abc
        );

        let mut out = [0; 32];
        Sha256::new_with_prefix(b"abc").finalize_into(&mut out);
        assert_eq!(out, abc);

        // Each of these leaves the hasher ready to be used again.
        let mut hasher = Sha256::new_with_prefix(b"something else");
        hasher.reset();
        hasher.update(b"abc");
        assert_eq!(hasher.finalize_reset(), abc);
        hasher.update(b"abc");
        out = [0; 32];
        hasher.finalize_into_reset(&mut out);
        assert_eq!(out, abc);
        assert_eq!(hasher.finalize(), Sha256::digest(b""));
    }
}
