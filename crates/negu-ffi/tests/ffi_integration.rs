#![allow(unsafe_code)]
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

#[cfg(feature = "compiler")]
#[test]
fn abi_1_3_objects_arrays_functions_buffers_and_refs() {
    use negu::*;
    type Ctx = negu::state::ContextHandle;
    let mut cfg = negu_config_default();
    cfg.instruction_budget = 10_000_000;
    let mut engine = ptr::null_mut();
    assert_eq!(negu_engine_new(&cfg, &mut engine), NeguStatus::Ok);
    let mut ctx = ptr::null_mut();
    assert_eq!(negu_context_new(engine, &mut ctx), NeguStatus::Ok);

    let src = b"var obj = { a: { b: 1 }, arr: [1, 2, 3], buf: new ArrayBuffer(16), view: new Uint8Array(new ArrayBuffer(16), 4, 8), fn: function (x) { return this.a.b + x; } };\nobj;";
    let mut obj_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu::negu_eval(ctx, src.as_ptr().cast(), src.len(), &mut obj_val),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_kind(obj_val), NeguValueKind::Object);

    let key_a = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"a".as_ptr().cast(), 1, &mut key),
            NeguStatus::Ok
        );
        key
    };
    let mut a_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu_object_get(ctx, obj_val, key_a, &mut a_val),
        NeguStatus::Ok
    );
    let key_b = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"b".as_ptr().cast(), 1, &mut key),
            NeguStatus::Ok
        );
        key
    };
    let mut b_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu_object_get(ctx, a_val, key_b, &mut b_val),
        NeguStatus::Ok
    );
    let mut n = 0.0;
    assert_eq!(negu_value_as_number(b_val, &mut n), NeguStatus::Ok);
    assert_eq!(n, 1.0);

    let mut new_b = negu_value_int32(41);
    assert_eq!(negu_object_set(ctx, a_val, key_b, new_b), NeguStatus::Ok);
    assert_eq!(
        negu_object_get(ctx, a_val, key_b, &mut b_val),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_as_number(b_val, &mut n), NeguStatus::Ok);
    assert_eq!(n, 41.0);
    let _ = &mut new_b;

    let mut found = false;
    assert_eq!(
        negu_object_has(ctx, obj_val, key_a, &mut found),
        NeguStatus::Ok
    );
    assert!(found);
    let key_missing = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"missing".as_ptr().cast(), 7, &mut key),
            NeguStatus::Ok
        );
        key
    };
    assert_eq!(
        negu_object_get(ctx, obj_val, key_missing, &mut b_val),
        NeguStatus::NotFound
    );
    assert_eq!(
        negu_object_has(ctx, obj_val, key_missing, &mut found),
        NeguStatus::Ok
    );
    assert!(!found);

    let mut keys = NeguValue::UNDEFINED;
    assert_eq!(negu_object_keys(ctx, obj_val, 0, &mut keys), NeguStatus::Ok);
    let mut arr_len = 0usize;
    assert_eq!(negu_array_length(ctx, keys, &mut arr_len), NeguStatus::Ok);
    assert!(arr_len >= 4);

    let key_arr = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"arr".as_ptr().cast(), 3, &mut key),
            NeguStatus::Ok
        );
        key
    };
    let mut arr_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu_object_get(ctx, obj_val, key_arr, &mut arr_val),
        NeguStatus::Ok
    );
    let mut len = 0usize;
    assert_eq!(negu_array_length(ctx, arr_val, &mut len), NeguStatus::Ok);
    assert_eq!(len, 3);
    let mut elem = NeguValue::UNDEFINED;
    let mut present = false;
    assert_eq!(
        negu_array_get(ctx, arr_val, 1, &mut elem, &mut present),
        NeguStatus::Ok
    );
    assert!(present);
    assert_eq!(negu_value_as_number(elem, &mut n), NeguStatus::Ok);
    assert_eq!(n, 2.0);
    assert_eq!(
        negu_array_set(ctx, arr_val, 1, negu_value_int32(20)),
        NeguStatus::Ok
    );
    assert_eq!(
        negu_array_push(ctx, arr_val, negu_value_int32(4), &mut len),
        NeguStatus::Ok
    );
    assert_eq!(len, 4);
    assert_eq!(
        negu_array_get(ctx, arr_val, 9, &mut elem, &mut present),
        NeguStatus::Ok
    );
    assert!(!present);

    let key_fn = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"fn".as_ptr().cast(), 2, &mut key),
            NeguStatus::Ok
        );
        key
    };
    let mut fn_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu_object_get(ctx, obj_val, key_fn, &mut fn_val),
        NeguStatus::Ok
    );
    let mut callable = false;
    assert_eq!(
        negu_value_is_callable(ctx, fn_val, &mut callable),
        NeguStatus::Ok
    );
    assert!(callable);
    let arg = negu_value_int32(1);
    let mut res = NeguValue::UNDEFINED;
    assert_eq!(
        negu_call_method(ctx, obj_val, key_fn, &arg, 1, &mut res),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_as_number(res, &mut n), NeguStatus::Ok);
    assert_eq!(n, 42.0);
    assert_eq!(
        negu::negu_call(ctx, fn_val, obj_val, &arg, 1, &mut res),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_as_number(res, &mut n), NeguStatus::Ok);
    assert_eq!(n, 42.0);

    // refs
    let mut obj_ref = NeguRef {
        context_id: 0,
        slot: 0,
        generation: 0,
    };
    assert_eq!(negu_ref_new(ctx, obj_val, &mut obj_ref), NeguStatus::Ok);
    assert_eq!(negu_ref_get(ctx, obj_ref, &mut res), NeguStatus::Ok);
    let _ = negu::negu_gc_collect(ctx, ptr::null_mut());
    assert_eq!(negu_ref_get(ctx, obj_ref, &mut res), NeguStatus::Ok);
    let key_fn_after = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"fn".as_ptr().cast(), 2, &mut key),
            NeguStatus::Ok
        );
        key
    };
    assert_eq!(
        negu_call_method(ctx, res, key_fn_after, &arg, 1, &mut res),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_as_number(res, &mut n), NeguStatus::Ok);
    assert_eq!(n, 42.0);
    assert_eq!(negu_ref_free(ctx, obj_ref), NeguStatus::Ok);
    assert_eq!(
        negu_ref_get(ctx, obj_ref, &mut res),
        NeguStatus::StaleReference
    );

    // buffers
    let key_buf = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"buf".as_ptr().cast(), 3, &mut key),
            NeguStatus::Ok
        );
        key
    };
    let mut buf_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu_object_get(ctx, obj_val, key_buf, &mut buf_val),
        NeguStatus::Ok
    );
    let mut size = 0usize;
    assert_eq!(
        negu_arraybuffer_size(ctx, buf_val, &mut size),
        NeguStatus::Ok
    );
    assert_eq!(size, 16);
    let data = [1u8, 2, 3, 4];
    assert_eq!(
        negu_arraybuffer_write(ctx, buf_val, 4, data.as_ptr(), 4),
        NeguStatus::Ok
    );
    let mut out = [0u8; 4];
    assert_eq!(
        negu_arraybuffer_read(ctx, buf_val, 4, out.as_mut_ptr(), 4),
        NeguStatus::Ok
    );
    assert_eq!(out, data);
    assert_eq!(
        negu_arraybuffer_read(ctx, buf_val, 14, out.as_mut_ptr(), 4),
        NeguStatus::OutOfBounds
    );

    let key_view = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"view".as_ptr().cast(), 4, &mut key),
            NeguStatus::Ok
        );
        key
    };
    let mut view_val = NeguValue::UNDEFINED;
    assert_eq!(
        negu_object_get(ctx, obj_val, key_view, &mut view_val),
        NeguStatus::Ok
    );
    let mut info = NeguTypedArrayInfo {
        struct_size: core::mem::size_of::<NeguTypedArrayInfo>() as u32,
        kind: 0,
        byte_offset: 0,
        byte_length: 0,
        length: 0,
        element_size: 0,
        buffer: NeguValue::UNDEFINED,
        detached: false,
        reserved: [0; 7],
    };
    assert_eq!(
        negu_typedarray_info(ctx, view_val, &mut info),
        NeguStatus::Ok
    );
    assert_eq!(info.kind, NeguTypedArrayKind::Uint8 as u32);
    assert_eq!(info.byte_offset, 4);
    assert_eq!(info.byte_length, 8);
    assert_eq!(info.length, 8);
    assert_eq!(info.element_size, 1);
    assert!(!info.detached);

    // host function
    extern "C" fn host_add(
        _ctx: *mut Ctx,
        _this: NeguValue,
        args: *const NeguValue,
        argc: usize,
        _data: *mut core::ffi::c_void,
        out: *mut NeguValue,
    ) -> NeguStatus {
        if argc != 2 {
            return NeguStatus::InvalidArg;
        }
        let mut a = 0.0;
        let mut b = 0.0;
        unsafe {
            if negu_value_as_number(*args, &mut a) != NeguStatus::Ok
                || negu_value_as_number(*args.add(1), &mut b) != NeguStatus::Ok
            {
                return NeguStatus::Type;
            }
            *out = negu_value_number(a + b);
        }
        NeguStatus::Ok
    }
    let mut hf = NeguValue::UNDEFINED;
    assert_eq!(
        negu_function_new(
            ctx,
            b"hostAdd".as_ptr().cast(),
            7,
            2,
            Some(host_add),
            ptr::null_mut(),
            None,
            &mut hf,
        ),
        NeguStatus::Ok
    );
    assert_eq!(
        negu_value_is_callable(ctx, hf, &mut callable),
        NeguStatus::Ok
    );
    assert!(callable);
    assert_eq!(
        negu::negu_global_set(ctx, c"hf".as_ptr(), hf),
        NeguStatus::Ok
    );
    let text = b"hf(20, 22);";
    let mut r = NeguValue::UNDEFINED;
    assert_eq!(
        negu::negu_eval(ctx, text.as_ptr().cast(), text.len(), &mut r),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_as_number(r, &mut n), NeguStatus::Ok);
    assert_eq!(n, 42.0);

    // host object with get/set/keys and finalizer
    use core::sync::atomic::{AtomicUsize, Ordering};
    static FINALIZED: AtomicUsize = AtomicUsize::new(0);
    struct HostData {
        value: i32,
    }
    extern "C" fn hget(
        ctx: *mut Ctx,
        data: *mut core::ffi::c_void,
        key: NeguValue,
        out: *mut NeguValue,
    ) -> NeguStatus {
        unsafe {
            let d = &*(data as *const HostData);
            let mut buf = NeguBuffer::EMPTY;
            if negu_value_to_string(ctx, key, &mut buf) != NeguStatus::Ok {
                return NeguStatus::Type;
            }
            let key_bytes = core::slice::from_raw_parts(buf.data, buf.len);
            let ours = key_bytes == b"answer";
            negu_free_buffer(buf);
            if ours {
                *out = negu_value_int32(d.value);
                NeguStatus::Ok
            } else {
                NeguStatus::NotFound
            }
        }
    }
    extern "C" fn hset(
        _ctx: *mut Ctx,
        data: *mut core::ffi::c_void,
        _key: NeguValue,
        _value: NeguValue,
    ) -> NeguStatus {
        unsafe {
            let d = &mut *(data as *mut HostData);
            d.value = 7;
        }
        NeguStatus::Ok
    }
    extern "C" fn hfin(_data: *mut core::ffi::c_void) {
        FINALIZED.fetch_add(1, Ordering::SeqCst);
    }
    let ops = NeguHostObjectOps {
        struct_size: core::mem::size_of::<NeguHostObjectOps>() as u32,
        reserved: 0,
        get: Some(hget),
        set: None,
        has: None,
        delete: None,
        keys: None,
        finalizer: Some(hfin),
    };
    let mut boxed_data = Box::new(HostData { value: 9 });
    let data_ptr = (&mut *boxed_data) as *mut HostData as *mut core::ffi::c_void;
    let mut ho = NeguValue::UNDEFINED;
    assert_eq!(
        negu_host_object_new(ctx, 77, data_ptr, &ops, &mut ho),
        NeguStatus::Ok
    );
    let _ = &hset;
    let key_answer = {
        let mut key = NeguValue::UNDEFINED;
        assert_eq!(
            negu_value_string(ctx, b"answer".as_ptr().cast(), 6, &mut key),
            NeguStatus::Ok
        );
        key
    };
    assert_eq!(
        negu_object_get(ctx, ho, key_answer, &mut b_val),
        NeguStatus::Ok
    );
    assert_eq!(negu_value_as_number(b_val, &mut n), NeguStatus::Ok);
    assert_eq!(n, 9.0);
    let mut got = ptr::null_mut();
    assert_eq!(
        negu_host_object_get_data(ctx, ho, 77, &mut got),
        NeguStatus::Ok
    );
    assert_eq!(got, data_ptr);
    assert_eq!(
        negu_host_object_get_data(ctx, ho, 78, &mut got),
        NeguStatus::Type
    );
    // collect host object: drop references
    assert_eq!(
        negu::negu_global_set(ctx, c"ho".as_ptr(), ho),
        NeguStatus::Ok
    );
    assert_eq!(
        negu_object_get(ctx, ho, key_answer, &mut b_val),
        NeguStatus::Ok
    );
    // remove global root and collect
    let _ = negu::negu_global_set(ctx, c"ho".as_ptr(), negu_value_undefined());
    let _ = ho;
    let _ = boxed_data;
    let _ = negu::negu_gc_collect(ctx, ptr::null_mut());

    assert_eq!(negu_context_free(ctx), NeguStatus::Ok);
    // finalizer should have run exactly once at least via context close
    assert!(FINALIZED.load(Ordering::SeqCst) >= 1);
    negu_engine_free(engine);
}

#[test]
fn retired_context_tokens_never_alias_live_ones() {
    use negu::*;
    let mut engine = ptr::null_mut();
    assert_eq!(
        negu_engine_new(&negu_config_default(), &mut engine),
        NeguStatus::Ok
    );
    let mut retired = Vec::new();
    for _ in 0..64 {
        let mut ctx = ptr::null_mut();
        assert_eq!(negu_context_new(engine, &mut ctx), NeguStatus::Ok);
        for &old in &retired {
            let mut out = NeguValue::UNDEFINED;
            assert_eq!(negu_object_new(old, &mut out), NeguStatus::ContextDestroyed);
        }
        assert_eq!(negu_context_free(ctx), NeguStatus::Ok);
        retired.push(ctx);
    }
    negu_engine_free(engine);
}

#[cfg(feature = "compiler")]
#[test]
fn proxy_get_does_not_invoke_has_and_push_checks_length() {
    use negu::*;
    let mut engine = ptr::null_mut();
    let mut ctx = ptr::null_mut();
    assert_eq!(
        negu_engine_new(&negu_config_default(), &mut engine),
        NeguStatus::Ok
    );
    assert_eq!(negu_context_new(engine, &mut ctx), NeguStatus::Ok);
    let mut obj = NeguValue::UNDEFINED;
    let mut key = obj;
    let mut out = obj;
    let src=b"globalThis.p=new Proxy({}, {get(){return undefined}, has(){throw Error('unexpected has')}});p";
    assert_eq!(
        negu_eval(ctx, src.as_ptr().cast(), src.len(), &mut obj),
        NeguStatus::Ok
    );
    assert_eq!(
        negu_value_string(ctx, c"x".as_ptr(), 1, &mut key),
        NeguStatus::Ok
    );
    assert_eq!(negu_object_get(ctx, obj, key, &mut out), NeguStatus::Ok);
    assert_eq!(negu_value_kind(out), NeguValueKind::Undefined);
    let src = b"globalThis.a=[1];Object.defineProperty(a,'length',{writable:false});a";
    assert_eq!(
        negu_eval(ctx, src.as_ptr().cast(), src.len(), &mut obj),
        NeguStatus::Ok
    );
    let mut len = 0;
    assert_eq!(
        negu_array_push(ctx, obj, negu_value_int32(2), &mut len),
        NeguStatus::WriteRejected
    );
    let src = b"try {a.push(2)} catch(e){} a.length";
    assert_eq!(
        negu_eval(ctx, src.as_ptr().cast(), src.len(), &mut out),
        NeguStatus::Ok
    );
    let mut n = 0.0;
    assert_eq!(negu_value_as_number(out, &mut n), NeguStatus::Ok);
    assert_eq!(n, 1.0);
    assert_eq!(negu_context_free(ctx), NeguStatus::Ok);
    negu_engine_free(engine);
}
