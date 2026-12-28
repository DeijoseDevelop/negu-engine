//! Pruebas de integración Rust sobre la ABI C de `libnegu` (incluyendo
//! compilación sin la feature opcional `compiler`).

use core::ptr;
#[cfg(feature = "compiler")]
use negu::negu_free_buffer;
use negu::{
    ABI_VERSION, NeguBuffer, NeguStatus, NeguValue, negu_abi_version, negu_compile_nbc,
    negu_config_default, negu_context_free, negu_context_new, negu_engine_free, negu_engine_new,
    negu_has_compiler, negu_has_intl, negu_module_free, negu_module_load_nbc, negu_run_module,
    negu_value_as_number,
};

#[test]
fn exposes_abi_version_and_executes_precompiled_nbc_in_all_feature_modes() {
    assert_eq!(negu_abi_version(), ABI_VERSION);
    assert_eq!(negu_has_compiler(), cfg!(feature = "compiler"));
    assert_eq!(
        negu_has_intl(),
        negu_engine::compiled_capabilities().has_intl
    );

    let mut cfg = negu_config_default();
    cfg.instruction_budget = 10_000;
    let mut engine = ptr::null_mut();
    assert_eq!(negu_engine_new(&cfg, &mut engine), NeguStatus::Ok);
    assert!(!engine.is_null());

    // Módulo .nbc mínimo equivalente a `1 + 2` (generado sin depender del compilador).
    let mut ctx = ptr::null_mut();
    assert_eq!(negu_context_new(engine, &mut ctx), NeguStatus::Ok);

    #[cfg(not(feature = "compiler"))]
    {
        let src = b"1 + 2;";
        let mut out_buf = NeguBuffer::EMPTY;
        assert_eq!(
            negu_compile_nbc(engine, src.as_ptr().cast(), src.len(), false, &mut out_buf),
            NeguStatus::CompilerDisabled
        );
        let mut out_val = NeguValue::UNDEFINED;
        assert_eq!(
            negu::negu_eval(ctx, src.as_ptr().cast(), src.len(), &mut out_val),
            NeguStatus::CompilerDisabled
        );
        // Comprobación de que el módulo verificable se puede cargar y ejecutar sin `compiler`.
        let nbc_bytes = include_bytes_minimal_add();
        let mut module = ptr::null_mut();
        assert_eq!(
            negu_module_load_nbc(engine, nbc_bytes.as_ptr(), nbc_bytes.len(), &mut module),
            NeguStatus::Ok
        );
        assert_eq!(negu_run_module(ctx, module, &mut out_val), NeguStatus::Ok);
        let mut number = 0.0f64;
        assert_eq!(negu_value_as_number(out_val, &mut number), NeguStatus::Ok);
        assert_eq!(number, 3.0);
        negu_module_free(module);
    }

    #[cfg(feature = "compiler")]
    {
        let src = b"1 + 2;";
        let mut nbc = NeguBuffer::EMPTY;
        assert_eq!(
            negu_compile_nbc(engine, src.as_ptr().cast(), src.len(), true, &mut nbc),
            NeguStatus::Ok
        );
        let mut module = ptr::null_mut();
        assert_eq!(
            negu_module_load_nbc(engine, nbc.data, nbc.len, &mut module),
            NeguStatus::Ok
        );
        negu_free_buffer(nbc);
        let mut out_val = NeguValue::UNDEFINED;
        assert_eq!(negu_run_module(ctx, module, &mut out_val), NeguStatus::Ok);
        let mut number = 0.0f64;
        assert_eq!(negu_value_as_number(out_val, &mut number), NeguStatus::Ok);
        assert_eq!(number, 3.0);
        negu_module_free(module);
    }

    // Rejección de sentinels internos enviados desde fuera.
    assert_eq!(
        negu::negu_value_kind(NeguValue {
            bits: 0xfff8_0000_0000_0004
        }),
        negu::NeguValueKind::Invalid
    );
    assert_eq!(
        negu::negu_value_kind(NeguValue {
            bits: 0xfff8_0000_0000_0005
        }),
        negu::NeguValueKind::Invalid
    );

    assert_eq!(negu_context_free(ctx), NeguStatus::Ok);
    negu_engine_free(engine);
}

#[cfg(feature = "compiler")]
#[test]
fn reentrant_generator_returns_js_error_across_c_abi() {
    let mut cfg = negu_config_default();
    cfg.instruction_budget = 100_000;
    let mut engine = ptr::null_mut();
    assert_eq!(negu_engine_new(&cfg, &mut engine), NeguStatus::Ok);
    let mut ctx = ptr::null_mut();
    assert_eq!(negu_context_new(engine, &mut ctx), NeguStatus::Ok);
    let src = b"function* g() { it.next(); yield 1; } var it = g(); it.next();";
    let mut out_val = NeguValue::UNDEFINED;
    let status = negu::negu_eval(ctx, src.as_ptr().cast(), src.len(), &mut out_val);
    assert_eq!(status, NeguStatus::Exception);
    assert_eq!(negu_context_free(ctx), NeguStatus::Ok);
    negu_engine_free(engine);
}

#[test]
fn ffi_guard_contains_panics_and_finalizer_panics() {
    let fallback = negu::state::ffi_guard(NeguStatus::Panic, || -> NeguStatus {
        panic!("panico simulado en frontera FFI");
    });
    assert_eq!(fallback, NeguStatus::Panic);

    let eng = std::sync::Arc::new(negu_engine::Engine::builder().build());
    // Un pánico en un finalizador Rust registrado en ContextHandle debe quedar contenido en Drop.
    let vm = eng.create_context().unwrap();
    let handle = negu::state::ContextHandle::new(std::sync::Arc::clone(&eng), vm);
    handle.push_finalizer(Box::new(|| panic!("panico simulado en finalizador")));
    drop(handle);
}

#[test]
fn abi_1_2_capabilities_and_installed_program_work_in_all_feature_modes() {
    let mut bad_cc = negu::NeguCompiledCapabilities {
        struct_size: 4,
        abi_version: 0,
        default_profile: 0,
        fixed_heap_status: 0,
        has_compiler: false,
        has_nano: false,
        has_full: false,
        has_debug: false,
        has_intl: false,
        has_fixed_handles: false,
        has_aot_hooks: false,
        has_t1: false,
        has_jit: false,
        reserved: [0; 7],
    };
    assert_eq!(
        negu::negu_compiled_capabilities(&mut bad_cc),
        NeguStatus::InvalidArg
    );
    bad_cc.struct_size = core::mem::size_of::<negu::NeguCompiledCapabilities>() as u32;
    assert_eq!(
        negu::negu_compiled_capabilities(&mut bad_cc),
        NeguStatus::Ok
    );
    assert_eq!(bad_cc.abi_version, ABI_VERSION);
    assert_eq!(bad_cc.has_compiler, cfg!(feature = "compiler"));
    assert_eq!(bad_cc.has_intl, negu_has_intl());

    let mut cfg = negu_config_default();
    cfg.instruction_budget = 10_000;
    let mut engine = ptr::null_mut();
    assert_eq!(negu_engine_new(&cfg, &mut engine), NeguStatus::Ok);
    let mut ctx = ptr::null_mut();
    assert_eq!(negu_context_new(engine, &mut ctx), NeguStatus::Ok);

    let nbc_bytes = include_bytes_minimal_add();

    let mut module = ptr::null_mut();
    assert_eq!(
        negu_module_load_nbc(engine, nbc_bytes.as_ptr(), nbc_bytes.len(), &mut module),
        NeguStatus::Ok
    );
    let mut prog = negu::NeguInstalledProgram {
        context_id: 0,
        slot: 0,
        generation: 0,
    };
    assert_eq!(
        negu::negu_module_install(ctx, module, &mut prog),
        NeguStatus::Ok
    );
    negu_module_free(module);
    let mut out = NeguValue::UNDEFINED;
    assert_eq!(
        negu::negu_program_invoke(ctx, prog, &mut out),
        NeguStatus::Ok
    );
    let mut num = 0.0;
    assert_eq!(negu_value_as_number(out, &mut num), NeguStatus::Ok);
    assert_eq!(num, 3.0);
    assert_eq!(negu::negu_program_uninstall(ctx, prog), NeguStatus::Ok);
    assert_eq!(
        negu::negu_program_invoke(ctx, prog, &mut out),
        NeguStatus::InvalidProgram
    );
    assert_eq!(negu_context_free(ctx), NeguStatus::Ok);
    negu_engine_free(engine);
}

fn include_bytes_minimal_add() -> Vec<u8> {
    use negu_bytecode::{AtomEntry, FunctionDesc, Module, NO_ATOM, NO_PARENT_FN, encode, op};
    let code = vec![op::LDI8, 1, op::STA, 0, op::LDI8, 2, op::ADD, 0, op::RET];
    encode(&Module {
        features: 0,
        entry_fn: 0,
        atoms: vec![AtomEntry::from_utf8("ok")],
        constants: vec![],
        functions: vec![FunctionDesc {
            name_atom: NO_ATOM,
            arity: 0,
            frame_size: 1,
            upvalue_count: 0,
            flags: 0,
            parent_fn: NO_PARENT_FN,
            code_offset: 0,
            code_len: code.len() as u32,
            upval_offset: 0,
            exc_start: 0,
            exc_count: 0,
        }],
        upvalues: vec![],
        code,
        exceptions: vec![],
        imports: vec![],
        exports: vec![],
        debug: vec![],
    })
    .unwrap()
}
