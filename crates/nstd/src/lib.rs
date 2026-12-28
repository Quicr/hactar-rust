//! Small `no_std`, no-allocator replacements for parts of the Rust standard
//! library, shared by the other crates in this workspace.

#![no_std]

pub mod hmac;
pub mod hmac_drbg;
pub mod log;
pub mod ring;
pub mod sha2;
pub mod vec;
