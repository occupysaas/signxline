//! Reads the input as a template. What is read is written, read again, and has
//! to be the same. Every problem is fine; only a panic or a crash fails.
#![no_main]

use libfuzzer_sys::fuzz_target;
use signxline_templates::{Values, parse};

fuzz_target!(|data: &[u8]| {
    match parse(data) {
        Ok(template) => {
            let again = parse(&template.to_json()).expect("what was written can be read");
            assert_eq!(template, again);
            assert_eq!(template.to_json(), again.to_json());
            let _ = template.fill(&Values::new());
            let _ = template.preview(&Values::new());
        }
        Err(problems) => assert!(!problems.first.is_empty() && problems.first.len() <= 100),
    }
});
