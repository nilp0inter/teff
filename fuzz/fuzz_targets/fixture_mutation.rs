#![no_main]

use libfuzzer_sys::fuzz_target;
use teff_fuzz::format::run_fixture_mutation;

fuzz_target!(|data: &[u8]| {
    run_fixture_mutation(data);
});
