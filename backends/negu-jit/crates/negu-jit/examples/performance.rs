//! Prueba instalada del piloto. La biblioteca C del paquete conserva T1.
#[path = "support/site.rs"]
mod site;

use negu_engine::{Engine, ExecutionTier, Value, deopt::call_with_leaf};
use negu_jit::JitConfig;
use site::Site;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let enabled = match args.as_slice() {
        [] => false,
        [flag] if flag == "--jit" => true,
        [flag] if flag == "--capabilities" => {
            println!(
                "os={} arch={} experimental=true jit_default=false backend={} ffi_jit=false",
                std::env::consts::OS,
                std::env::consts::ARCH,
                if cfg!(all(
                    any(
                        target_os = "linux",
                        all(target_os = "windows", target_env = "msvc")
                    ),
                    any(
                        target_arch = "x86_64",
                        all(target_arch = "aarch64", target_endian = "little")
                    ),
                    target_pointer_width = "64"
                )) {
                    if cfg!(target_arch = "aarch64") {
                        "baseline-aarch64"
                    } else {
                        "baseline-x64"
                    }
                } else {
                    "none"
                }
            );
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("uso: negu-performance [--capabilities | --jit]");
            return ExitCode::FAILURE;
        }
    };
    let engine = Engine::builder().execution_tier(ExecutionTier::T1).build();
    let mut ctx = engine.create_context().unwrap();
    let image = engine
        .load_nbc(
            &engine
                .compile_to_nbc("function add(x){return x+1;} add;")
                .unwrap(),
        )
        .unwrap();
    let callee = engine.run_module(&mut ctx, image.clone()).unwrap();
    let args = [Value::from_int32(41)];
    let mut site = Site::new(
        image,
        1,
        JitConfig {
            enabled,
            ..Default::default()
        },
        0,
    );
    let value = if enabled {
        call_with_leaf(&mut ctx, callee, Value::UNDEFINED, &args, 1000, |leaf| {
            site.enter(leaf)
        })
        .unwrap()
    } else {
        engine
            .call_function(&mut ctx, callee, Value::UNDEFINED, &args)
            .unwrap()
    };
    assert_eq!(value.as_number(), Some(42.0));
    if enabled {
        site.observe((1000 - ctx.last_budget_left) as u64);
    }
    let entries = site.jit.stats().native_entries;
    let exits = site.jit.stats().deopt_exits;
    let reason = match (enabled, entries, exits) {
        (false, _, _) => "disabled".into(),
        (_, _, 1..) => "guard".into(),
        (_, 0, _) => site.rejection(),
        _ => "none".into(),
    };
    println!("result=42 native_entries={entries} deopts={exits} reason={reason}");
    site.jit.retire_all();
    if entries == u64::from(enabled) && exits == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
