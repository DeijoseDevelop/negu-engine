#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data) {
        let _ = negu_compiler::compile_to_nbc(src, negu_compiler::CompileOptions { emit_debug: false });
    }
});
