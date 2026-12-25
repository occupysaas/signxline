//! The contract tool of signxline.
//!
//! `extract` copies the operations listed in `api/operations.yaml` out of the
//! pinned eSignature swagger 2.0 file, with names and schemas only, and
//! `check` confirms that a committed contract is what `extract` writes.
//! [`Contract`] reads the committed contract and checks response bodies
//! against it. `request_names` writes the field names of the request bodies as
//! the Rust table that signxline-api is built with. The tool is not shipped.

pub mod contract;
pub mod extract;
pub mod names;

pub use contract::{Contract, ContractError};
pub use extract::{
    ExtractError, LICENCE_NOTICE, OperationRef, PINNED_COMMIT, PINNED_FILE, PINNED_REPOSITORY,
    Provenance, SdkRef, check, extract, parse_operations, sort_keys, to_yaml,
};
pub use names::{NamesError, request_bodies, request_names, variant};
