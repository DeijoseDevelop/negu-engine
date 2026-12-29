//! Q1: el rechazo anterior a la publicación conserva una sola ejecución en T1.
use negu_engine::{Engine, ExecutionTier};
use negu_jit::{JitConfig, JitEngine, JitError};

#[test]
fn unavailable_jit_preserves_interpreter_effects() {
    let engine = Engine::builder().execution_tier(ExecutionTier::T1).build();
    let image = engine
        .load_nbc(
            &engine
                .compile_to_nbc(
                    "var count=0; function inc(x){return x+1;} count=inc(count); count;",
                )
                .unwrap(),
        )
        .unwrap();
    for enabled in [false, true] {
        if enabled
            && cfg!(all(
                any(
                    target_os = "linux",
                    all(target_os = "windows", target_env = "msvc")
                ),
                any(
                    target_arch = "x86_64",
                    all(target_arch = "aarch64", target_endian = "little")
                ),
                target_pointer_width = "64"
            ))
        {
            continue;
        }
        let mut ctx = engine.create_context().unwrap();
        let mut jit = JitEngine::new(JitConfig {
            enabled,
            ..Default::default()
        });
        let mut calls = 0;
        let value = jit.compile_or_fallback(
            &image,
            1,
            |_, _| panic!("entrada nativa inesperada"),
            |reason| {
                assert_eq!(
                    reason,
                    if enabled {
                        JitError::UnsupportedPlatform
                    } else {
                        JitError::Disabled
                    }
                );
                calls += 1;
                engine.run_module(&mut ctx, image.clone()).unwrap()
            },
        );
        assert_eq!(calls, 1);
        assert_eq!(value.as_number(), Some(1.0));
        assert_eq!(jit.stats().native_entries, 0);
        assert_eq!(jit.stats().code_bytes_used, 0);
        assert_eq!(jit.stats().metadata_bytes_used, 0);
    }
}
