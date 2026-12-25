//! What the one hashing at start costs (Plan 1.4b Task 9a): the build ID
//! of the debug `signxline` binary, with its time and the file's size
//! printed (`cargo test -p signxline --test build_id -- --nocapture`). It
//! makes no assertion on the time.

use std::path::Path;
use std::time::Instant;

use signxline::build_id::build_id_of;

#[test]
fn build_id_timed() {
    let path = Path::new(env!("CARGO_BIN_EXE_signxline"));
    let size = std::fs::metadata(path).expect("the binary's size").len();
    let started = Instant::now();
    let id = build_id_of(path).expect("the binary's build ID");
    let elapsed = started.elapsed();
    assert_eq!(id.as_str().len(), 64, "{id:?}");
    println!(
        "build ID of the signxline binary: {size} bytes hashed in {:.3} s",
        elapsed.as_secs_f64()
    );
}
