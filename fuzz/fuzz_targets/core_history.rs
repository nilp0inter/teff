#![no_main]

use libfuzzer_sys::fuzz_target;
use teff_fuzz::history::run_core_history;

fuzz_target!(|data: &[u8]| {
    run_core_history(data);
});
