//! Reads the input as the body of a create, first through the check of the
//! refused fields and then as the definition, as the server does. Every
//! error is fine; only a panic or a crash fails. Then checks what matching
//! field names in any case did to the text (`signxline_api::names::fuzz`).
#![no_main]

use libfuzzer_sys::fuzz_target;
use signxline_api::fields::check_fields;
use signxline_api::json::parse_json;
use signxline_api::model::EnvelopeDefinition;
use signxline_api::names::fuzz;
use signxline_api::RequestBody;

fuzz_target!(|data: &[u8]| {
    if check_fields(data).is_ok() {
        let _ = parse_json::<EnvelopeDefinition>(data);
    }
    fuzz(data, EnvelopeDefinition::CONTRACT);
});
