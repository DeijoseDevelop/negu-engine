//! Puntos de entrada `extern "C"` de `libnegu` (`ADR-0017`).
//!
//! Este es el ÚNICO archivo del workspace donde se permite `unsafe`, aislado
//! estrictamente a la validación y conversión de punteros crudos de la ABI C.
//! Cada bloque `unsafe` documenta su invariante en un comentario `// SAFETY:`.
#![allow(unsafe_code, clippy::not_unsafe_ptr_arg_deref)]

use core::ffi::{CStr, c_char, c_void};
use core::ptr;
use core::slice;
use std::cell::Cell;
use std::sync::Arc;

use negu_engine::{Engine, Error, InstalledProgram, Value, VmContext, disassemble};

#[cfg(not(feature = "compiler"))]
use crate::state::ERROR_KIND_VERIFY;
use crate::state::{
    ABI_VERSION, ContextHandle, EngineHandle, InterruptHandleWrapper, ModuleHandle, NeguBuffer,
    NeguCompiledCapabilities, NeguContextCapabilities, NeguEngineConfig, NeguEngineConfigV10,
    NeguErrorInfo, NeguHeapStats, NeguInstalledProgram, NeguStatus, NeguValue, NeguValueKind,
    VERSION_CSTR, ffi_guard, map_error, status_to_vm_error,
};

// La llamada síncrona puede prestar los argumentos. Los jobs conservan su Vec.
const INLINE_ARGS: usize = 4;

pub type NeguNativeFn = Option<
    extern "C" fn(
        ctx: *mut ContextHandle,
        this_val: NeguValue,
        args: *const NeguValue,
        argc: usize,
        user_data: *mut c_void,
        out_result: *mut NeguValue,
    ) -> NeguStatus,
>;

pub type NeguFinalizerFn = Option<extern "C" fn(user_data: *mut c_void)>;

struct ActiveVmGuard<'a> {
    slot: &'a Cell<*mut VmContext>,
    ptr: *mut VmContext,
}

impl Drop for ActiveVmGuard<'_> {
    fn drop(&mut self) {
        self.slot.set(self.ptr);
    }
}

struct OwnedVmGuard<'a> {
    slot: &'a Cell<Option<Box<VmContext>>>,
    vm: Option<Box<VmContext>>,
}

impl Drop for OwnedVmGuard<'_> {
    fn drop(&mut self) {
        self.slot.set(self.vm.take());
    }
}

/// Adquiere acceso exclusivo temporal al `VmContext` mediante el patrón baton
/// sin crear nunca `&mut ContextHandle` sobre el puntero externo.
fn with_vm<R>(
    handle: &ContextHandle,
    f: impl FnOnce(&mut VmContext) -> Result<R, NeguStatus>,
) -> Result<R, NeguStatus> {
    handle.check_thread()?;
    let active = handle.active_vm.replace(ptr::null_mut());
    if !active.is_null() {
        let guard = ActiveVmGuard {
            slot: &handle.active_vm,
            ptr: active,
        };
        // SAFETY: `active` fue instalado por la trampolín de `negu_register_native`
        // en este mismo hilo y se retiró del `Cell` con `replace(null_mut())`, por lo
        // que no existe otro `&mut VmContext` vivo durante esta llamada.
        let vm_ref = unsafe { &mut *guard.ptr };
        return f(vm_ref);
    }
    let boxed = handle.vm.take().ok_or(NeguStatus::InvalidArg)?;
    let mut guard = OwnedVmGuard {
        slot: &handle.vm,
        vm: Some(boxed),
    };
    let vm_ref = guard.vm.as_deref_mut().ok_or(NeguStatus::InvalidArg)?;
    f(vm_ref)
}

fn read_bytes<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8], NeguStatus> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(NeguStatus::InvalidArg);
    }
    // SAFETY: el llamador C garantiza `ptr` válido para `len` bytes legibles.
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

fn read_utf8<'a>(ptr: *const c_char, len: usize) -> Result<&'a str, NeguStatus> {
    let bytes = read_bytes(ptr.cast::<u8>(), len)?;
    core::str::from_utf8(bytes).map_err(|_| NeguStatus::InvalidArg)
}

fn read_cstr<'a>(ptr: *const c_char) -> Result<&'a str, NeguStatus> {
    if ptr.is_null() {
        return Err(NeguStatus::InvalidArg);
    }
    // SAFETY: el llamador C garantiza una cadena terminada en NUL.
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| NeguStatus::InvalidArg)
}

fn read_values<'a>(ptr: *const NeguValue, len: usize) -> Result<&'a [NeguValue], NeguStatus> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(NeguStatus::InvalidArg);
    }
    // SAFETY: el llamador C garantiza `ptr` válido para `len` elementos `NeguValue`.
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

fn write_out<T>(out: *mut T, value: T) -> Result<(), NeguStatus> {
    if out.is_null() {
        return Err(NeguStatus::InvalidArg);
    }
    // SAFETY: el llamador C garantiza un puntero escribible y alineado a `T`.
    unsafe { out.write(value) };
    Ok(())
}

// --- Versión e introspección ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_version_string() -> *const c_char {
    VERSION_CSTR.as_ptr().cast::<c_char>()
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_has_compiler() -> bool {
    cfg!(feature = "compiler")
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_has_intl() -> bool {
    negu_engine::compiled_capabilities().has_intl
}

// --- Motor ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_config_default() -> NeguEngineConfig {
    ffi_guard(
        NeguEngineConfig {
            struct_size: 0,
            reserved: 0,
            instruction_budget: 0,
            heap_limit_bytes: 0,
            stack_limit: 0,
            max_jobs: 0,
            max_modules: 0,
            execution_tier: 0,
            reserved2: 0,
            ic_budget_bytes: 0,
        },
        NeguEngineConfig::default_v1,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_engine_new(
    config: *const NeguEngineConfig,
    out_engine: *mut *mut EngineHandle,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_engine.is_null() {
            return NeguStatus::InvalidArg;
        }
        let cfg = if config.is_null() {
            NeguEngineConfig::default_v1()
        } else {
            // SAFETY: comprobamos `!config.is_null()`; primero leemos únicamente
            // `struct_size` (4 bytes iniciales comunes a todas las versiones) para
            // evitar leer más allá de un struct ABI 1.0.0 en la pila del llamador.
            let sz = unsafe { ptr::read(config.cast::<u32>()) } as usize;
            if sz == core::mem::size_of::<NeguEngineConfigV10>() {
                // SAFETY: `struct_size` coincide exactamente con `NeguEngineConfigV10`.
                let v10 = unsafe { ptr::read(config.cast::<NeguEngineConfigV10>()) };
                NeguEngineConfig::from_v10(v10)
            } else if sz == core::mem::size_of::<NeguEngineConfig>() {
                // SAFETY: `struct_size` coincide exactamente con `NeguEngineConfig` v1.1.
                unsafe { ptr::read(config) }
            } else {
                return NeguStatus::InvalidArg;
            }
        };
        let engine = match cfg.build_engine() {
            Ok(e) => e,
            Err(status) => return status,
        };
        let boxed = Box::new(EngineHandle {
            engine: Arc::new(engine),
        });
        let raw = Box::into_raw(boxed);
        if write_out(out_engine, raw).is_err() {
            // SAFETY: `raw` fue recién creado con `Box::into_raw` y no escapó.
            unsafe { drop(Box::from_raw(raw)) };
            return NeguStatus::InvalidArg;
        }
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_engine_free(engine: *mut EngineHandle) {
    ffi_guard((), || {
        if !engine.is_null() {
            // SAFETY: propiedad exclusiva entregada por `negu_engine_new`.
            unsafe { drop(Box::from_raw(engine)) };
        }
    });
}

// --- Compilación y módulos compartibles ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_compile_nbc(
    engine: *const EngineHandle,
    source: *const c_char,
    source_len: usize,
    strip_debug: bool,
    out_nbc: *mut NeguBuffer,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if engine.is_null() || out_nbc.is_null() {
            return NeguStatus::InvalidArg;
        }
        let src = match read_utf8(source, source_len) {
            Ok(s) => s,
            Err(status) => return status,
        };
        #[cfg(feature = "compiler")]
        {
            // SAFETY: `engine` no es nulo y solo se lee `&EngineHandle` (`Sync`).
            let eng = unsafe { &*engine };
            let compiled = if strip_debug {
                eng.engine.compile_to_nbc_compact(src)
            } else {
                eng.engine.compile_to_nbc(src)
            };
            match compiled {
                Ok(bytes) => {
                    let _ = write_out(out_nbc, NeguBuffer::from_bytes(bytes));
                    NeguStatus::Ok
                }
                Err(Error::SyntaxError(_)) => NeguStatus::Syntax,
                Err(_) => NeguStatus::Verify,
            }
        }
        #[cfg(not(feature = "compiler"))]
        {
            let _ = (src, strip_debug);
            let _ = write_out(out_nbc, NeguBuffer::EMPTY);
            NeguStatus::CompilerDisabled
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_module_load_nbc(
    engine: *const EngineHandle,
    bytes: *const u8,
    len: usize,
    out_module: *mut *mut ModuleHandle,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if engine.is_null() || out_module.is_null() {
            return NeguStatus::InvalidArg;
        }
        let raw = match read_bytes(bytes, len) {
            Ok(b) => b,
            Err(status) => return status,
        };
        // SAFETY: `engine` no es nulo y `EngineHandle` es `Sync`.
        let eng = unsafe { &*engine };
        match eng.engine.load_nbc(raw) {
            Ok(module) => {
                let handle = Box::into_raw(Box::new(ModuleHandle { module }));
                let _ = write_out(out_module, handle);
                NeguStatus::Ok
            }
            Err(_) => NeguStatus::Verify,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_module_disassemble(
    module: *const ModuleHandle,
    out_text: *mut NeguBuffer,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if module.is_null() || out_text.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `module` no es nulo y es inmutable (`Send + Sync`).
        let handle = unsafe { &*module };
        let text = disassemble(&handle.module);
        let _ = write_out(out_text, NeguBuffer::from_utf8_string(&text));
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_module_clone(module: *const ModuleHandle) -> *mut ModuleHandle {
    ffi_guard(ptr::null_mut(), || {
        if module.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: `module` no es nulo y `Arc::clone` es atómico y thread-safe.
        let handle = unsafe { &*module };
        Box::into_raw(Box::new(ModuleHandle {
            module: Arc::clone(&handle.module),
        }))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_module_free(module: *mut ModuleHandle) {
    ffi_guard((), || {
        if !module.is_null() {
            // SAFETY: propiedad exclusiva entregada por `negu_module_load_nbc` o `clone`.
            unsafe { drop(Box::from_raw(module)) };
        }
    });
}

// --- Contextos ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_new(
    engine: *const EngineHandle,
    out_ctx: *mut *mut ContextHandle,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if engine.is_null() || out_ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `engine` no es nulo y es `Sync`.
        let eng = unsafe { &*engine };
        match eng.engine.create_context() {
            Ok(vm) => {
                let ctx = Box::into_raw(Box::new(ContextHandle::new(Arc::clone(&eng.engine), vm)));
                let _ = write_out(out_ctx, ctx);
                NeguStatus::Ok
            }
            Err(Error::OutOfMemory) => NeguStatus::Oom,
            Err(_) => NeguStatus::Type,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_free(ctx: *mut ContextHandle) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let check = {
            // SAFETY: solo se obtiene `&ContextHandle` para comprobar afinidad de
            // hilo y que no exista reentrada activa antes de tomar propiedad.
            let handle = unsafe { &*ctx };
            handle.validate_free()
        };
        if let Err(status) = check {
            return status;
        }
        // SAFETY: `validate_free` confirmó hilo creador y ausencia de reentrada;
        // la referencia compartida anterior ya terminó su alcance.
        unsafe { drop(Box::from_raw(ctx)) };
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_last_error(
    ctx: *const ContextHandle,
    out_text: *mut NeguBuffer,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_text.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        let msg = handle.last_error_copy();
        let _ = write_out(out_text, NeguBuffer::from_utf8_string(&msg));
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_heap_stats(
    ctx: *const ContextHandle,
    out_stats: *mut NeguHeapStats,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_stats.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `out_stats` no es nulo; comprobamos `struct_size` antes de escribir.
        let struct_size = unsafe { (*out_stats).struct_size };
        if (struct_size as usize) < core::mem::size_of::<NeguHeapStats>() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| Ok(NeguHeapStats::from_engine(vm.heap_stats()))) {
            Ok(stats) => {
                let _ = write_out(out_stats, stats);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_gc_collect(
    ctx: *mut ContextHandle,
    out_reclaimed_bytes: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| Ok(vm.collect_garbage())) {
            Ok(reclaimed) => {
                if !out_reclaimed_bytes.is_null() {
                    let _ = write_out(out_reclaimed_bytes, reclaimed);
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

// --- Ejecución, callbacks nativos y cola de jobs ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_eval(
    ctx: *mut ContextHandle,
    source: *const c_char,
    source_len: usize,
    out_result: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let src = match read_utf8(source, source_len) {
            Ok(s) => s,
            Err(status) => return status,
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        #[cfg(feature = "compiler")]
        {
            match with_vm(handle, |vm| {
                handle
                    .engine
                    .eval_in(vm, src)
                    .map_err(|err| map_error(handle, err))
            }) {
                Ok(val) => {
                    if !out_result.is_null() {
                        let _ = write_out(out_result, NeguValue::from_value(val));
                    }
                    NeguStatus::Ok
                }
                Err(status) => status,
            }
        }
        #[cfg(not(feature = "compiler"))]
        {
            let _ = (src, out_result);
            handle.set_last_error(
                NeguStatus::CompilerDisabled,
                ERROR_KIND_VERIFY,
                true,
                String::from("libnegu compilado sin la feature `compiler`."),
            );
            NeguStatus::CompilerDisabled
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_run_module(
    ctx: *mut ContextHandle,
    module: *const ModuleHandle,
    out_result: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || module.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` y `module` no son nulos; `ContextHandle` se lee por `&`.
        let handle = unsafe { &*ctx };
        let mod_handle = unsafe { &*module };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            handle
                .engine
                .run_module(vm, Arc::clone(&mod_handle.module))
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(val) => {
                if !out_result.is_null() {
                    let _ = write_out(out_result, NeguValue::from_value(val));
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_call(
    ctx: *mut ContextHandle,
    callee: NeguValue,
    this_val: NeguValue,
    args: *const NeguValue,
    argc: usize,
    out_result: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(callee_v) = callee.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(this_v) = this_val.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let raw_args = match read_values(args, argc) {
            Ok(s) => s,
            Err(status) => return status,
        };
        let mut inline = [Value::UNDEFINED; INLINE_ARGS];
        let mut overflow;
        let arg_vals = if raw_args.len() <= INLINE_ARGS {
            &mut inline[..raw_args.len()]
        } else {
            overflow = vec![Value::UNDEFINED; raw_args.len()];
            &mut overflow[..]
        };
        for (slot, &a) in arg_vals.iter_mut().zip(raw_args) {
            let Some(v) = a.to_value() else {
                return NeguStatus::InvalidArg;
            };
            *slot = v;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            handle
                .engine
                .call_function(vm, callee_v, this_v, arg_vals)
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(val) => {
                if !out_result.is_null() {
                    let _ = write_out(out_result, NeguValue::from_value(val));
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_register_native(
    ctx: *mut ContextHandle,
    name: *const c_char,
    arity: u8,
    callback: NeguNativeFn,
    user_data: *mut c_void,
    finalizer: NeguFinalizerFn,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(cb_fn) = callback else {
            return NeguStatus::InvalidArg;
        };
        let fn_name = match read_cstr(name) {
            Ok(s) => s,
            Err(status) => return status,
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }

        // Convertimos punteros crudos a `usize` dentro del closure para mantener
        // `HostCallback` limpio y libre de `unsafe` fuera de este archivo.
        let ctx_addr = ctx as usize;
        let data_addr = user_data as usize;
        let reg_res = with_vm(handle, |vm| {
            let host_cb = Engine::make_host_callback(move |vm_ref, this_v, args| {
                let ctx_ptr = ctx_addr as *mut ContextHandle;
                let data_ptr = data_addr as *mut c_void;
                // SAFETY: el `HostCallback` vive dentro de `VmContext`, que se
                // destruye antes de liberar `ContextHandle` en `Drop`. Además,
                // `negu_context_free` rechaza liberar mientras `active_vm != null`.
                let ctx_handle = unsafe { &*ctx_ptr };
                let prev = ctx_handle.active_vm.replace(vm_ref as *mut VmContext);
                let _guard = ActiveVmGuard {
                    slot: &ctx_handle.active_vm,
                    ptr: prev,
                };
                let mut inline = [NeguValue::UNDEFINED; INLINE_ARGS];
                let overflow;
                let c_args = if args.len() <= INLINE_ARGS {
                    for (slot, &arg) in inline.iter_mut().zip(args) {
                        *slot = NeguValue::from_value(arg);
                    }
                    &inline[..args.len()]
                } else {
                    overflow = args
                        .iter()
                        .copied()
                        .map(NeguValue::from_value)
                        .collect::<Vec<_>>();
                    &overflow[..]
                };
                let mut out_val = NeguValue::UNDEFINED;
                let status = cb_fn(
                    ctx_ptr,
                    NeguValue::from_value(this_v),
                    c_args.as_ptr(),
                    c_args.len(),
                    data_ptr,
                    &mut out_val,
                );
                if status != NeguStatus::Ok {
                    return Err(status_to_vm_error(status));
                }
                let val = out_val.to_value().ok_or(negu_engine::VmError::TypeError)?;
                // Validamos que el handle retornado pertenezca a este contexto.
                let slot_ptr = ctx_handle.active_vm.replace(ptr::null_mut());
                let check = if !slot_ptr.is_null() {
                    let g = ActiveVmGuard {
                        slot: &ctx_handle.active_vm,
                        ptr: slot_ptr,
                    };
                    // SAFETY: acceso exclusivo temporal tras vaciar `active_vm`.
                    unsafe { &*g.ptr }.validate_value(val)
                } else {
                    Ok(())
                };
                check?;
                Ok(val)
            });
            Engine::register_native(vm, fn_name, arity, host_cb)
                .map_err(|err| map_error(handle, err))
        });

        match reg_res {
            Ok(()) => {
                if let Some(fin_fn) = finalizer {
                    let fin_data = user_data as usize;
                    handle.push_finalizer(Box::new(move || fin_fn(fin_data as *mut c_void)));
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_enqueue_job(
    ctx: *mut ContextHandle,
    callee: NeguValue,
    this_val: NeguValue,
    args: *const NeguValue,
    argc: usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(callee_v) = callee.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(this_v) = this_val.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let raw_args = match read_values(args, argc) {
            Ok(s) => s,
            Err(status) => return status,
        };
        let mut arg_vals = Vec::with_capacity(raw_args.len());
        for &a in raw_args {
            let Some(v) = a.to_value() else {
                return NeguStatus::InvalidArg;
            };
            arg_vals.push(v);
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            Engine::enqueue_job(vm, callee_v, this_v, arg_vals)
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_poll_jobs(
    ctx: *mut ContextHandle,
    max_jobs: usize,
    out_executed: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            handle
                .engine
                .poll_jobs(vm, max_jobs)
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(executed) => {
                if !out_executed.is_null() {
                    let _ = write_out(out_executed, executed);
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_pending_jobs(
    ctx: *const ContextHandle,
    out_pending: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_pending.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| Ok(vm.pending_jobs())) {
            Ok(pending) => {
                let _ = write_out(out_pending, pending);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

// --- Cancelación asíncrona ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_interrupt_handle_new(
    ctx: *const ContextHandle,
    out_handle: *mut *mut InterruptHandleWrapper,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_handle.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| Ok(vm.interrupt_handle())) {
            Ok(ih) => {
                let raw = Box::into_raw(Box::new(InterruptHandleWrapper { handle: ih }));
                let _ = write_out(out_handle, raw);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_interrupt(handle: *const InterruptHandleWrapper) {
    ffi_guard((), || {
        if !handle.is_null() {
            // SAFETY: `InterruptHandle` usa `Arc<AtomicBool>` (`Send + Sync`).
            unsafe { &*handle }.handle.request_interrupt();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_interrupt_clear(handle: *const InterruptHandleWrapper) {
    ffi_guard((), || {
        if !handle.is_null() {
            // SAFETY: `InterruptHandle` usa `Arc<AtomicBool>` (`Send + Sync`).
            unsafe { &*handle }.handle.clear();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_is_interrupted(handle: *const InterruptHandleWrapper) -> bool {
    ffi_guard(false, || {
        if handle.is_null() {
            return false;
        }
        // SAFETY: `InterruptHandle` usa `Arc<AtomicBool>` (`Send + Sync`).
        unsafe { &*handle }.handle.is_interrupted()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_interrupt_handle_free(handle: *mut InterruptHandleWrapper) {
    ffi_guard((), || {
        if !handle.is_null() {
            // SAFETY: propiedad exclusiva entregada por `negu_interrupt_handle_new`.
            unsafe { drop(Box::from_raw(handle)) };
        }
    });
}

// --- Globales y raíces explícitas ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_global_get(
    ctx: *const ContextHandle,
    name: *const c_char,
    out_value: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_value.is_null() {
            return NeguStatus::InvalidArg;
        }
        let prop = match read_cstr(name) {
            Ok(s) => s,
            Err(status) => return status,
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            vm.get_global(prop)
                .map_err(|e| map_error(handle, Error::from(e)))
        }) {
            Ok(val) => {
                let _ = write_out(out_value, NeguValue::from_value(val));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_global_set(
    ctx: *mut ContextHandle,
    name: *const c_char,
    value: NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let prop = match read_cstr(name) {
            Ok(s) => s,
            Err(status) => return status,
        };
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            vm.set_global(prop, val)
                .map_err(|e| map_error(handle, Error::from(e)))
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_root_scope_open(
    ctx: *mut ContextHandle,
    out_scope: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_scope.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| Ok(vm.roots.len())) {
            Ok(mark) => {
                let _ = write_out(out_scope, mark);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_root_push(ctx: *mut ContextHandle, value: NeguValue) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            vm.validate_value(val)
                .map_err(|e| map_error(handle, Error::from(e)))?;
            vm.roots.push(val);
            Ok(())
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_root_scope_close(ctx: *mut ContextHandle, scope: usize) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            if scope > vm.roots.len() {
                return Err(NeguStatus::InvalidArg);
            }
            while vm.roots.len() > scope {
                let _ = vm.roots.pop();
            }
            Ok(())
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

// --- Valores ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_undefined() -> NeguValue {
    NeguValue::UNDEFINED
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_null() -> NeguValue {
    NeguValue::from_value(Value::NULL)
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_bool(value: bool) -> NeguValue {
    NeguValue::from_value(Value::from_bool(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_int32(value: i32) -> NeguValue {
    NeguValue::from_value(Value::from_int32(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_number(value: f64) -> NeguValue {
    NeguValue::from_value(Value::from_f64(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_string(
    ctx: *mut ContextHandle,
    utf8: *const c_char,
    len: usize,
    out_value: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_value.is_null() {
            return NeguStatus::InvalidArg;
        }
        let text = match read_utf8(utf8, len) {
            Ok(s) => s,
            Err(status) => return status,
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            vm.alloc_string_utf8(text)
                .map_err(|e| map_error(handle, Error::from(e)))
        }) {
            Ok(val) => {
                let _ = write_out(out_value, NeguValue::from_value(val));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_kind(value: NeguValue) -> NeguValueKind {
    ffi_guard(NeguValueKind::Invalid, || NeguValueKind::of(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_as_bool(value: NeguValue, out_bool: *mut bool) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_bool.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(b) = value.to_value().and_then(Value::as_bool) else {
            return NeguStatus::Type;
        };
        let _ = write_out(out_bool, b);
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_as_number(value: NeguValue, out_number: *mut f64) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_number.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(n) = value.to_value().and_then(Value::as_number) else {
            return NeguStatus::Type;
        };
        let _ = write_out(out_number, n);
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_to_string(
    ctx: *const ContextHandle,
    value: NeguValue,
    out_text: *mut NeguBuffer,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_text.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            vm.validate_value(val)
                .map_err(|e| map_error(handle, Error::from(e)))?;
            Ok(vm.format_value(val))
        }) {
            Ok(text) => {
                let _ = write_out(out_text, NeguBuffer::from_utf8_string(&text));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

// --- Memoria ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_free_buffer(buffer: NeguBuffer) {
    ffi_guard((), || {
        if !buffer.data.is_null() && buffer.cap > 0 {
            let safe_len = buffer.len.min(buffer.cap);
            // SAFETY: `buffer` proviene de `NeguBuffer::from_bytes` o `from_utf8_string`
            // con `Vec::as_mut_ptr()` y `Vec::capacity()` exactos.
            unsafe { drop(Vec::from_raw_parts(buffer.data, safe_len, buffer.cap)) };
        }
    });
}

// --- ABI 1.2.0: capacidades, programas instalados y errores estructurados ---

#[unsafe(no_mangle)]
pub extern "C" fn negu_compiled_capabilities(
    out_caps: *mut NeguCompiledCapabilities,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_caps.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `out_caps` no es nulo; comprobamos `struct_size` antes de escribir.
        let struct_size = unsafe { ptr::read(out_caps.cast::<u32>()) } as usize;
        if struct_size != core::mem::size_of::<NeguCompiledCapabilities>() {
            return NeguStatus::InvalidArg;
        }
        let caps = NeguCompiledCapabilities::from_engine(negu_engine::compiled_capabilities());
        let _ = write_out(out_caps, caps);
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_capabilities(
    ctx: *const ContextHandle,
    out_caps: *mut NeguContextCapabilities,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_caps.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `out_caps` no es nulo; validamos `struct_size` exacto.
        let struct_size = unsafe { ptr::read(out_caps.cast::<u32>()) } as usize;
        if struct_size != core::mem::size_of::<NeguContextCapabilities>() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        match with_vm(handle, |vm| {
            let caps = handle.engine.context_capabilities(vm);
            Ok(NeguContextCapabilities::from_engine(
                caps,
                handle.engine.instruction_budget(),
                vm.last_budget_left,
                handle.engine.stack_limit(),
                vm.installed_program_count(),
            ))
        }) {
            Ok(out) => {
                let _ = write_out(out_caps, out);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_module_ref_count(
    module: *const ModuleHandle,
    out_refs: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if module.is_null() || out_refs.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `module` no es nulo e inmutable (`Send + Sync`).
        let handle = unsafe { &*module };
        let _ = write_out(out_refs, Arc::strong_count(&handle.module));
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_module_install(
    ctx: *mut ContextHandle,
    module: *const ModuleHandle,
    out_program: *mut NeguInstalledProgram,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || module.is_null() || out_program.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` y `module` no son nulos; `ContextHandle` se lee por `&`.
        let handle = unsafe { &*ctx };
        let mod_handle = unsafe { &*module };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            handle
                .engine
                .install_module(vm, Arc::clone(&mod_handle.module))
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(prog) => {
                let _ = write_out(
                    out_program,
                    NeguInstalledProgram {
                        context_id: prog.context_id(),
                        slot: prog.slot(),
                        generation: prog.generation(),
                    },
                );
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_program_invoke(
    ctx: *mut ContextHandle,
    program: NeguInstalledProgram,
    out_result: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        let prog = InstalledProgram::from_raw(program.context_id, program.slot, program.generation);
        match with_vm(handle, |vm| {
            handle
                .engine
                .invoke(vm, prog)
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(val) => {
                if !out_result.is_null() {
                    let _ = write_out(out_result, NeguValue::from_value(val));
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_program_uninstall(
    ctx: *mut ContextHandle,
    program: NeguInstalledProgram,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        let prog = InstalledProgram::from_raw(program.context_id, program.slot, program.generation);
        match with_vm(handle, |vm| {
            handle
                .engine
                .uninstall(vm, prog)
                .map_err(|err| map_error(handle, err))
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_last_error_info(
    ctx: *const ContextHandle,
    out_info: *mut NeguErrorInfo,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() || out_info.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `out_info` no es nulo; comprobamos `struct_size` exacto.
        let struct_size = unsafe { ptr::read(out_info.cast::<u32>()) } as usize;
        if struct_size != core::mem::size_of::<NeguErrorInfo>() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        let _ = write_out(out_info, handle.last_error_info());
        NeguStatus::Ok
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_context_clear_error(ctx: *mut ContextHandle) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if ctx.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `ctx` no es nulo y solo se obtiene `&ContextHandle`.
        let handle = unsafe { &*ctx };
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        NeguStatus::Ok
    })
}
