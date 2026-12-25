//! Primitives shared by every layer of the service crate: clock, randomness, hex encoding and
//! private-directory handling. Nothing here knows about requests, storage rows or the wire.

pub mod accept;
pub mod fs;
pub mod process;

use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use lade_core::domain::ids::{self as core_ids, Uuid};
use lade_protocol::types::Timestamp;
pub use lade_protocol::types::lower_hex as hex;
use sha2::{Digest as _, Sha256};

#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The current time as a domain timestamp.
#[must_use]
pub fn ts_now() -> core_ids::Timestamp {
    core_ids::Timestamp::from_unix_ms(now_ms())
}

/// The wire timestamp for `ms` milliseconds since the Unix epoch, or the epoch itself when `ms`
/// is negative or past year 9999.
///
/// # Panics
///
/// Never: the epoch is always representable.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "lade-protocol offers no infallible epoch Timestamp; from_unix_ms(0) always succeeds"
)]
pub fn wire_ts(ms: i64) -> Timestamp {
    Timestamp::from_unix_ms(ms)
        .or_else(|| Timestamp::from_unix_ms(0))
        .expect("epoch is representable")
}

/// The directory the environment variable `name` holds, unless it is unset or not absolute.
#[must_use]
pub fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
}

/// Fills `buf` from the kernel's random source.
///
/// # Errors
///
/// Returns the error from opening or reading `/dev/urandom`.
pub fn random_fill(buf: &mut [u8]) -> io::Result<()> {
    File::open("/dev/urandom")?.read_exact(buf)
}

/// A fresh random v4 UUID from the kernel's random source.
///
/// # Panics
///
/// Panics when `/dev/urandom` cannot be read. Every identifier and capability the service
/// mints depends on it, so there is no safe way to continue without it.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "no identifier can be minted without kernel randomness; there is no degraded mode"
)]
pub fn new_uuid() -> Uuid {
    let mut bytes = [0u8; 16];
    random_fill(&mut bytes).expect("kernel random source unavailable");
    Uuid::from_random_bytes(bytes)
}

/// A SHA-256 hasher fed with everything `reader` yields.
pub(crate) fn sha256_reader(mut reader: impl Read) -> io::Result<Sha256> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 << 10];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => return Ok(hasher),
            Ok(n) => hasher.update(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_comparison() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
