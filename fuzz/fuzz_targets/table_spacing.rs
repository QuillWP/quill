#![no_main]
use libfuzzer_sys::fuzz_target;
#[path = "../support/table_spacing.rs"]
mod table_spacing;
fuzz_target!(|data: &[u8]| table_spacing::exercise(data));
