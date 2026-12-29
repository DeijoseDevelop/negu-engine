#![cfg(all(feature = "nano", feature = "compiler"))]

use negu_engine::{Engine, Error, Nano, VerifyError, VmContext};
use std::sync::Arc;

#[test]
fn nano_accepts_external_bytecode_and_isolates_its_globals() {
    let compiler = Engine::new(10000);
    let mut nano = Nano::new(10000, Default::default()).unwrap();
    for (source, expected) in [
        ("function add(x){return x+1;} add(41);", "42"),
        (
            "typeof Promise + typeof Map + typeof eval;",
            "undefinedundefinedundefined",
        ),
        ("JSON.stringify([1,2]);", "[1,2]"),
        ("Object.fromEntries([['q',1]]).q;", "1"),
    ] {
        let bytes = compiler.compile_to_nbc_compact(source).unwrap();
        let out = nano.run(Arc::from(bytes)).unwrap();
        assert_eq!(nano.format_value(out), expected);
    }
    assert!(
        compiler
            .eval("typeof Map === 'function';")
            .unwrap()
            .as_bool()
            .unwrap()
    );
}

#[test]
fn nano_rejects_implicit_requirements_before_side_effects() {
    let compiler = Engine::new(10000);
    let mut nano = Nano::new(10000, Default::default()).unwrap();
    for src in [
        "1n;",
        "function f(){return /a/;}",
        "async function f(){}",
        "function* f(){yield 1;}",
    ] {
        let bytes = compiler
            .compile_to_nbc(&format!("var touched=1; {src}"))
            .unwrap();
        let module = compiler.load_nbc(&bytes).unwrap();
        assert!(matches!(
            nano.run_module(module),
            Err(Error::VerifyError(VerifyError::RequiresModernRuntime))
        ));
    }
    let check = compiler.compile_to_nbc("typeof touched;").unwrap();
    let out = nano.run(Arc::from(check)).unwrap();
    assert_eq!(nano.format_value(out), "undefined");
}

#[test]
fn nano_enforces_limits_and_rejects_module_bindings() {
    let compiler = Engine::new(10000);
    let image = compiler
        .compile_module_to_nbc("export const n = 1;")
        .unwrap();
    let mut nano = Nano::new(64, Default::default()).unwrap();
    assert!(matches!(
        nano.run(Arc::from(image)),
        Err(Error::VerifyError(VerifyError::RequiresModernRuntime))
    ));
    let loop_image = compiler.compile_to_nbc_compact("while(true) {}").unwrap();
    assert!(matches!(
        nano.run(Arc::from(loop_image)),
        Err(Error::BudgetExceeded)
    ));
    nano.interrupt_handle().request_interrupt();
    let image = compiler.compile_to_nbc_compact("1;").unwrap();
    assert!(matches!(
        nano.run(Arc::from(image)),
        Err(Error::Interrupted)
    ));
}

#[test]
fn only_installed_prototypes_survive_collection() {
    let engine = Engine::new(10000);
    let mut nano = VmContext::nano(Default::default()).unwrap();
    let mut core = engine.create_context().unwrap();
    assert!(nano.intrinsics.modern().is_err());
    assert!(core.intrinsics.modern().is_ok());
    let object_count = nano.heap_diagnostics().live_objects;
    nano.collect_garbage();
    core.collect_garbage();
    assert_eq!(nano.heap_diagnostics().live_objects, object_count);
    let bytes = engine.compile_to_nbc("[1,2].join('-');").unwrap();
    let value = engine
        .run_module(&mut nano, engine.load_nbc(&bytes).unwrap())
        .unwrap();
    assert_eq!(nano.format_value(value), "1-2");
    let value = engine
        .eval_in(&mut core, "var m = new Map(); m.set('k', 42); m.get('k');")
        .unwrap();
    assert_eq!(core.format_value(value), "42");
}

#[test]
fn nano_keeps_essential_dispatch_without_modern_tables() {
    let compiler = Engine::new(10000);
    let mut nano = Nano::new(10000, Default::default()).unwrap();
    for (source, expected) in [
        ("'abc'.replace('b', 'B').split('').join('-');", "a-B-c"),
        ("var count=0; for (var n of [2,3,4]) count+=n; count;", "9"),
        (
            "var caught=false; try { new Function('return 1'); } catch(e){caught=e instanceof TypeError;} caught;",
            "true",
        ),
        ("var o={x:2}; o.x+=40; o.x;", "42"),
    ] {
        let bytes = compiler.compile_to_nbc(source).unwrap();
        let value = nano.run(Arc::from(bytes)).unwrap();
        assert_eq!(nano.format_value(value), expected, "{source}");
    }
    nano.register_native(
        "inspectModule",
        0,
        Engine::make_host_callback(|ctx, _, _| {
            for m in &ctx.modules {
                assert_eq!(m.bigint_consts.capacity(), 0);
            }
            assert_eq!(ctx.tier1.ic_table_bytes(), 0);
            Ok(negu_engine::Value::UNDEFINED)
        }),
    )
    .unwrap();
    let bytes = compiler
        .compile_to_nbc("'string'; inspectModule();")
        .unwrap();
    nano.run(Arc::from(bytes)).unwrap();
}

#[test]
fn context_size() {
    eprintln!("VmContext {} B", std::mem::size_of::<VmContext>());
}
#[test]
fn contracts() {
    use negu_engine::{ExecutionTier, FixedHeapStatus, Profile::*, compiled_capabilities};
    assert_eq!(negu_engine::Profile::all(), [Nano, Core, Full, Performance]);
    assert_eq!(
        Engine::new(1).profile(),
        if cfg!(feature = "full") { Full } else { Core }
    );
    assert_eq!(negu_engine::Nano::profile_spec(), Nano.spec());
    assert!(!Performance.spec().supports_jit);
    assert!(
        VmContext::nano(Default::default())
            .unwrap()
            .modern()
            .is_none()
    );

    let cc = compiled_capabilities();
    assert_eq!(cc.has_compiler, cfg!(feature = "compiler"));
    assert_eq!(cc.has_nano, cfg!(feature = "nano"));
    assert_eq!(cc.has_full, cfg!(feature = "full"));
    assert_eq!(cc.has_debug, cfg!(feature = "debug"));
    assert_eq!(cc.has_intl, cfg!(feature = "intl"));
    assert_eq!(cc.has_fixed_handles, cfg!(feature = "fixed-handles"));
    assert_eq!(cc.has_aot_hooks, cfg!(feature = "aot-hooks"));
    assert!(cc.has_t1);
    assert!(!cc.has_jit);
    assert_eq!(
        cc.fixed_heap_status,
        if cfg!(feature = "fixed-handles") {
            FixedHeapStatus::FullFixedBuffer
        } else {
            FixedHeapStatus::DynamicOnly
        }
    );

    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(10_000)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let core_caps = engine.context_capabilities(&ctx);
    assert_eq!(core_caps.profile, engine.profile());
    assert_eq!(core_caps.execution_tier, ExecutionTier::T1);
    assert!(core_caps.modern_stdlib);
    assert!(core_caps.has_modules);
    assert_eq!(core_caps.has_intl, cfg!(feature = "intl"));
    assert!(!core_caps.has_clock);
    assert!(!core_caps.has_random);
    assert_eq!(core_caps.fixed_heap_status, FixedHeapStatus::DynamicOnly);
    ctx.set_clock(std::rc::Rc::new(|| 0.0));
    ctx.set_random(std::rc::Rc::new(|| 0.5));
    let core_caps2 = engine.context_capabilities(&ctx);
    assert!(core_caps2.has_clock);
    assert!(core_caps2.has_random);

    let nano = negu_engine::Nano::new(10_000, Default::default()).unwrap();
    let nano_caps = nano.capabilities();
    assert_eq!(nano_caps.profile, Nano);
    assert_eq!(nano_caps.execution_tier, ExecutionTier::T0);
    assert!(!nano_caps.modern_stdlib);
    assert!(!nano_caps.has_compiler_eval);
    assert!(!nano_caps.has_modules);
    assert!(!nano_caps.has_intl);
    assert_eq!(nano_caps.ic_budget_bytes, 0);
    assert_eq!(nano_caps.fixed_heap_status, FixedHeapStatus::DynamicOnly);

    #[cfg(feature = "fixed-handles")]
    {
        let nano_fh =
            negu_engine::Nano::with_fixed_handles(10_000, Default::default(), 512, 512).unwrap();
        assert_eq!(
            nano_fh.capabilities().fixed_heap_status,
            FixedHeapStatus::FixedHandleTablesOnly
        );
        let mut buf = vec![0u8; 64 * 1024];
        let fnano = negu_engine::FixedNano::new(&mut buf, 10_000).unwrap();
        let fcaps = negu_engine::fixed_nano_capabilities(&fnano);
        assert_eq!(fcaps.profile, Nano);
        assert_eq!(fcaps.execution_tier, ExecutionTier::T0);
        assert_eq!(fcaps.fixed_heap_status, FixedHeapStatus::FullFixedBuffer);
        assert_eq!(fcaps.heap_limit_bytes, 64 * 1024);
    }
}

#[test]
fn profile_bootstrap_sizes() {
    let e = Engine::new(10000);
    let ctx = e.create_context().unwrap();
    let d = ctx.heap_diagnostics();
    let n = Nano::new(10000, Default::default())
        .unwrap()
        .heap_diagnostics();
    eprintln!(
        "bootstrap Core/Full {} B, Nano {} B",
        d.allocated_bytes, n.allocated_bytes
    );
    assert!(d.allocated_bytes > n.allocated_bytes);
}
