#![no_main]

use libfuzzer_sys::fuzz_target;
use teff_fuzz::service::run_service_external;

fuzz_target!(|data: &[u8]| {
    run_service_external(data);
});
