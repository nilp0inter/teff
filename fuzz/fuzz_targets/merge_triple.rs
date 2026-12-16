#![no_main]

use libfuzzer_sys::fuzz_target;
use teff_fuzz::merge::run_merge_triple;

fuzz_target!(|data: &[u8]| {
    run_merge_triple(data);
});
