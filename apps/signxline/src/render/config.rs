//! The `render` section of the configuration (Plan 1.4b spec §10.4, §10.5).
//!
//! `crate::config::check_render` refuses a value out of its range, naming
//! the key; `serve` runs it for every role, as the worker role starts
//! children too.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The slots of each kind: 1 to 64.
pub const WORKERS_RANGE: RangeInclusive<u64> = 1..=64;
/// The address-space limit of each child, in MiB: 256 to 65,536.
pub const MEMORY_MIB_RANGE: RangeInclusive<u64> = 256..=65_536;
/// Each CPU-time and wall-clock limit, in seconds: 1 to 600.
pub const SECS_RANGE: RangeInclusive<u64> = 1..=600;

/// The render worker's slots and limits. A section that leaves a key out
/// keeps its default; an unknown key is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RenderConfig {
    /// Slots for inline preparation: sends, tabs after the send.
    pub send_workers: u32,
    /// Slots for the `prepare_envelope` job.
    pub job_workers: u32,
    /// Slots for the page operations.
    pub image_workers: u32,
    /// The address-space limit of each child, in MiB.
    pub memory_mib: u64,
    /// The CPU-time limit of a child that prepares a document, in seconds.
    pub prepare_cpu_secs: u64,
    /// The wall-clock limit of a child that prepares a document, in seconds.
    pub prepare_wall_secs: u64,
    /// The CPU-time limit of a child of a page operation, in seconds.
    pub image_cpu_secs: u64,
    /// The wall-clock limit of a child of a page operation, in seconds; also
    /// the longest a page operation waits for a slot.
    pub image_wall_secs: u64,
    /// Outside Linux the memory limit is not enforced, and `serve` refuses
    /// to start unless this is `true` (spec §10.5). On Linux it changes
    /// nothing.
    pub allow_unenforced_memory_limit: bool,
}

impl Default for RenderConfig {
    fn default() -> Self {
        RenderConfig {
            send_workers: 2,
            job_workers: 1,
            image_workers: 2,
            memory_mib: 2048,
            prepare_cpu_secs: 20,
            prepare_wall_secs: 30,
            image_cpu_secs: 10,
            image_wall_secs: 15,
            allow_unenforced_memory_limit: false,
        }
    }
}
