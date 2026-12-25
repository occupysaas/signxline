//! The build ID (Plan 1.4b spec §9.2): the SHA-256, in lower-case hex, of
//! the bytes of the running executable. A document's preparation mark holds
//! it, so a draft prepared by another build is prepared again.
//!
//! The file is the one whose identity `WorkerExe::running` records: on
//! Linux `/proc/self/exe`, which names the running file also after an
//! upgrade renamed another over its path; elsewhere `current_exe()`. It is
//! hashed once per process, in chunks: a debug build is about 300 MB.
//! Errors name the kind of the failure only, never a path.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};
use signxline_api::BuildId;

/// The bytes read into the hasher at a time.
const CHUNK: usize = 1 << 20;

/// The result of the one hashing of this process, an error included.
static BUILD_ID: OnceLock<Result<BuildId, String>> = OnceLock::new();

/// The hashings [`build_id`] started (tests only).
#[cfg(test)]
static HASHINGS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The build ID of the running executable, computed on the first call and
/// kept, an error included, for every later one. It reads the whole
/// executable: call it off the async runtime's threads.
pub fn build_id() -> Result<BuildId, String> {
    BUILD_ID
        .get_or_init(|| {
            #[cfg(test)]
            HASHINGS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            running_exe().and_then(|path| build_id_of(&path))
        })
        .clone()
}

/// The file [`build_id`] hashes.
fn running_exe() -> Result<PathBuf, String> {
    if cfg!(target_os = "linux") {
        return Ok(PathBuf::from("/proc/self/exe"));
    }
    std::env::current_exe().map_err(|e| unreadable(&e))
}

/// The SHA-256 of the file at `path`, in lower-case hex, read in chunks of
/// 1 MiB: the whole file is never in memory.
pub fn build_id_of(path: &Path) -> Result<BuildId, String> {
    let mut file = File::open(path).map_err(|e| unreadable(&e))?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; CHUNK];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => hasher.update(&chunk[..read]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(unreadable(&e)),
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest.iter() {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(BuildId::new(hex))
}

/// The error's kind only: no path.
fn unreadable(e: &io::Error) -> String {
    format!("the executable cannot be read ({})", e.kind())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    fn hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn build_id_is_sha256_of_the_executable() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("signxline");
        // More than two chunks, and not a multiple of one.
        let bytes: Vec<u8> = (0..CHUNK * 2 + 12_345)
            .map(|i| (i.wrapping_mul(31) ^ (i >> 7)) as u8)
            .collect();
        std::fs::write(&path, &bytes).unwrap();
        let id = build_id_of(&path).expect("a build ID");
        assert_eq!(id.as_str(), hex(&bytes));
        assert_eq!(id.as_str().len(), 64);
        let lower_hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        assert!(id.as_str().bytes().all(lower_hex), "{id:?}");
    }

    #[test]
    fn unreadable_path_is_an_error() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("no-such-signxline");
        let err = build_id_of(&path).expect_err("a missing file has no build ID");
        assert!(!err.contains("no-such-signxline"), "{err}");
        assert!(!err.contains(&dir.path().display().to_string()), "{err}");
    }

    /// No other test of this binary calls `build_id()`, so the counter
    /// counts this test's calls only.
    #[test]
    fn build_id_computed_once() {
        let first = build_id();
        let second = build_id();
        assert_eq!(HASHINGS.load(Ordering::SeqCst), 1);
        assert_eq!(first, second);
        assert!(first.is_ok(), "{first:?}");
    }
}
