#![no_main]

use libfuzzer_sys::fuzz_target;
use teff_format::Document;
use teff_fuzz::format::assert_format_invariants;

fuzz_target!(|data: &[u8]| {
    let document = Document::parse(data);
    assert_format_invariants(data, &document);
});
