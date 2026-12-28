#![cfg(feature = "compiler")]

use std::sync::Arc;

use negu_bytecode::{Constant, SectionKind};
#[allow(unused_imports)]
use negu_engine::HeapConfig;
use negu_engine::{Engine, Error, Value, decode_and_verify};

#[test]
fn d3_installed_program_reuses_slots_without_leaking_roots_or_objects() {
    let engine = Engine::builder()
        .instruction_budget(100_000)
        .max_modules(4)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let raw = engine
        .compile_to_nbc("const msg = 'hola'; let x = 20; msg.length + x;")
        .unwrap();
    let verified = engine.load_nbc(&raw).unwrap();

    let before_roots = ctx.roots.len();
    let before_diag = ctx.heap_diagnostics();
    let prog = engine
        .install_module(&mut ctx, Arc::clone(&verified))
        .unwrap();
    assert_eq!(ctx.installed_program_count(), 1);
    assert_eq!(ctx.roots.len(), before_roots);

    for _ in 0..10_000 {
        let v = engine.invoke(&mut ctx, prog).unwrap();
        assert_eq!(v.as_number(), Some(24.0));
    }
    let _ = ctx.collect_garbage();
    let mid_diag = ctx.heap_diagnostics();
    assert_eq!(ctx.installed_program_count(), 1);
    assert_eq!(ctx.roots.len(), before_roots);
    assert_eq!(mid_diag.live_objects, before_diag.live_objects);
    assert_eq!(mid_diag.live_strings, before_diag.live_strings + 1);

    // Compartir `Arc<VerifiedModule>` entre dos contextos y rechazar mezcla.
    let mut ctx2 = engine.create_context().unwrap();
    let prog2 = engine
        .install_module(&mut ctx2, Arc::clone(&verified))
        .unwrap();
    assert_eq!(
        engine.invoke(&mut ctx, prog2).err(),
        Some(Error::InvalidProgram)
    );
    assert_eq!(
        engine.uninstall(&mut ctx, prog2).err(),
        Some(Error::InvalidProgram)
    );
    assert_eq!(
        engine.invoke(&mut ctx2, prog2).unwrap().as_number(),
        Some(24.0)
    );
    engine.uninstall(&mut ctx2, prog2).unwrap();

    // Desinstalar libera slot y constantes del heap y suelta la referencia Arc.
    engine.uninstall(&mut ctx, prog).unwrap();
    let _ = ctx.collect_garbage();
    assert_eq!(ctx.installed_program_count(), 0);
    assert_eq!(ctx.roots.len(), before_roots);
    assert_eq!(Arc::strong_count(&verified), 1);
    assert_eq!(
        ctx.heap_diagnostics().live_strings,
        before_diag.live_strings
    );
    assert_eq!(
        engine.invoke(&mut ctx, prog).err(),
        Some(Error::InvalidProgram)
    );
    assert_eq!(
        engine.uninstall(&mut ctx, prog).err(),
        Some(Error::InvalidProgram)
    );

    // Reutilización cíclica de slots con `max_modules = 4`.
    for i in 0..500u32 {
        let src = format!("'s{i}'; {i} + 1;");
        let m = engine
            .load_nbc(&engine.compile_to_nbc(&src).unwrap())
            .unwrap();
        let p = engine.install_module(&mut ctx, m).unwrap();
        assert_eq!(
            engine.invoke(&mut ctx, p).unwrap().as_number(),
            Some((i + 1) as f64)
        );
        engine.uninstall(&mut ctx, p).unwrap();
        assert_eq!(
            engine.invoke(&mut ctx, p).err(),
            Some(Error::InvalidProgram)
        );
    }
    assert_eq!(ctx.installed_program_count(), 0);
    assert_eq!(ctx.roots.len(), before_roots);
}

#[test]
fn d3_escaped_closure_from_uninstalled_module_fails_with_invalid_program() {
    let engine = Engine::builder().instruction_budget(100_000).build();
    let mut ctx = engine.create_context().unwrap();
    let raw = engine
        .compile_to_nbc("globalThis.leaked = function() { return 7; }; globalThis.leaked;")
        .unwrap();
    let prog = engine
        .install_module(&mut ctx, engine.load_nbc(&raw).unwrap())
        .unwrap();
    let _ = engine.invoke(&mut ctx, prog).unwrap();
    let leaked = ctx.get_global("leaked").unwrap();
    assert_eq!(
        engine
            .call_function(&mut ctx, leaked, Value::UNDEFINED, &[])
            .unwrap()
            .as_number(),
        Some(7.0)
    );
    engine.uninstall(&mut ctx, prog).unwrap();
    assert_eq!(
        engine
            .call_function(&mut ctx, leaked, Value::UNDEFINED, &[])
            .err(),
        Some(Error::InvalidProgram)
    );
}

#[test]
fn d3_respects_budget_and_interrupt_across_invoke() {
    let engine = Engine::builder().instruction_budget(50).build();
    let mut ctx = engine.create_context().unwrap();
    let raw = engine
        .compile_to_nbc("let s = 0; for (let i = 0; i < 1000; i++) s += i; s;")
        .unwrap();
    let prog = engine
        .install_module(&mut ctx, engine.load_nbc(&raw).unwrap())
        .unwrap();
    assert_eq!(
        engine.invoke(&mut ctx, prog).err(),
        Some(Error::BudgetExceeded)
    );
    let irq = ctx.interrupt_handle();
    irq.request_interrupt();
    assert_eq!(
        engine.invoke(&mut ctx, prog).err(),
        Some(Error::Interrupted)
    );
    irq.clear();
    engine.uninstall(&mut ctx, prog).unwrap();
}

#[cfg(feature = "nano")]
#[test]
fn d3_dynamic_nano_install_invoke_10000_and_modern_rejection() {
    let engine = Engine::builder().instruction_budget(100_000).build();
    let raw = engine
        .compile_to_nbc("const s = 'hi'; s.length + 40;")
        .unwrap();
    let shared: Arc<[u8]> = Arc::from(raw.into_boxed_slice());
    let mut nano = negu_engine::Nano::new(100_000, HeapConfig::default()).unwrap();
    let base_diag = nano.heap_diagnostics();
    let p = nano.install(shared).unwrap();
    for _ in 0..10_000 {
        assert_eq!(nano.invoke(p).unwrap().as_number(), Some(42.0));
    }
    #[cfg(feature = "fixed-handles")]
    let _ = nano.collect_garbage();
    let mid_diag = nano.heap_diagnostics();
    assert_eq!(mid_diag.live_objects, base_diag.live_objects);
    assert_eq!(mid_diag.live_strings, base_diag.live_strings + 1);
    nano.uninstall(p).unwrap();
    #[cfg(feature = "fixed-handles")]
    {
        let _ = nano.collect_garbage();
        assert_eq!(nano.heap_diagnostics().live_strings, base_diag.live_strings);
    }
    assert_eq!(nano.invoke(p).err(), Some(Error::InvalidProgram));

    let modern_raw = engine.compile_to_nbc("10n + 2n;").unwrap();
    assert_eq!(
        nano.install(Arc::from(modern_raw.into_boxed_slice())).err(),
        Some(Error::VerifyError(
            negu_engine::VerifyError::RequiresModernRuntime
        ))
    );
}

#[test]
fn d6_int32_constants_neg_zero_nan_and_determinism() {
    let engine = Engine::builder().instruction_budget(100_000).build();
    let src = "const a = 1000; const b = -200000; const c = 2147483647; const d = -2147483648; const nz = -0; JSON.stringify([a, b, c, d, Object.is(nz, 0), Object.is(nz, -0)]);";
    let b1 = engine.compile_to_nbc_compact(src).unwrap();
    let b2 = engine.compile_to_nbc_compact(src).unwrap();
    assert_eq!(b1, b2);

    let m = decode_and_verify(&b1).unwrap();
    assert!(m.constants().contains(&Constant::Int32(1000)));
    assert!(m.constants().contains(&Constant::Int32(-200_000)));
    assert!(m.constants().contains(&Constant::Int32(i32::MAX)));
    assert!(m.constants().contains(&Constant::Int32(i32::MIN)));
    assert!(
        m.constants()
            .contains(&Constant::Float64((-0.0f64).to_bits()))
    );
    assert!(m.sections().iter().all(|s| s.kind != SectionKind::Modules));

    let mut ctx = engine.create_context().unwrap();
    let out = engine.eval_in(&mut ctx, src).unwrap();
    assert_eq!(
        ctx.format_value(out),
        "[1000,-200000,2147483647,-2147483648,false,true]"
    );
}

#[test]
fn d6_executes_frozen_v10_v11_v12_images() {
    let engine = Engine::builder().instruction_budget(10_000).build();
    for minor in [0u16, 1, 2] {
        let mut out = Vec::new();
        out.extend_from_slice(b"NEGU");
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&minor.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&5u16.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        let atoms = 0u32.to_le_bytes();
        let consts = 0u32.to_le_bytes();
        let mut funcs = Vec::new();
        funcs.extend_from_slice(&0u32.to_le_bytes());
        funcs.extend_from_slice(&1u32.to_le_bytes());
        funcs.extend_from_slice(&0u32.to_le_bytes());
        funcs.extend_from_slice(&u32::MAX.to_le_bytes());
        funcs.extend_from_slice(&0u16.to_le_bytes());
        funcs.extend_from_slice(&1u16.to_le_bytes());
        funcs.extend_from_slice(&0u16.to_le_bytes());
        funcs.extend_from_slice(&0u16.to_le_bytes());
        funcs.extend_from_slice(&u32::MAX.to_le_bytes());
        funcs.extend_from_slice(&0u32.to_le_bytes());
        funcs.extend_from_slice(&3u32.to_le_bytes());
        funcs.extend_from_slice(&0u32.to_le_bytes());
        funcs.extend_from_slice(&0u32.to_le_bytes());
        funcs.extend_from_slice(&0u32.to_le_bytes());
        let code = [negu_bytecode::op::LDI8, 42, negu_bytecode::op::RET];
        let exc = 0u32.to_le_bytes();
        let payload_start = 34 + 5 * 20;
        let total =
            payload_start + atoms.len() + consts.len() + funcs.len() + code.len() + exc.len();
        out.extend_from_slice(&(total as u64).to_le_bytes());
        let mut off = payload_start as u64;
        for (kind, len) in [
            (1u16, atoms.len()),
            (2u16, consts.len()),
            (3u16, funcs.len()),
            (4u16, code.len()),
            (5u16, exc.len()),
        ] {
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&(len as u64).to_le_bytes());
            off += len as u64;
        }
        out.extend_from_slice(&atoms);
        out.extend_from_slice(&consts);
        out.extend_from_slice(&funcs);
        out.extend_from_slice(&code);
        out.extend_from_slice(&exc);
        let crc = negu_bytecode::checksum::crc64_xz_with_zero_range(
            &out,
            negu_bytecode::CHECKSUM_OFFSET,
            negu_bytecode::CHECKSUM_END,
        );
        out[negu_bytecode::CHECKSUM_OFFSET..negu_bytecode::CHECKSUM_END]
            .copy_from_slice(&crc.to_le_bytes());

        let m = engine.load_nbc(&out).unwrap();
        let mut ctx = engine.create_context().unwrap();
        assert_eq!(
            engine.run_module(&mut ctx, m).unwrap().as_number(),
            Some(42.0)
        );
    }
}
