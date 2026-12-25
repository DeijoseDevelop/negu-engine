#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data) {
        let engine = negu_engine::Engine::builder()
            .instruction_budget(50_000)
            .heap_limit(1024 * 1024)
            .stack_limit(64)
            .build();
        if let Ok(mut ctx) = engine.create_context() {
            let _ = engine.eval_in(&mut ctx, src);
            let _ = ctx.collect_garbage();
        }
    }
});
