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
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use negu_engine::{AtomId, Engine, Error, InstalledProgram, Value, VmContext, disassemble};

#[cfg(not(feature = "compiler"))]
use crate::state::ERROR_KIND_VERIFY;
use crate::state::{
    ABI_VERSION, ContextHandle, EngineHandle, InterruptHandleWrapper, ModuleHandle, NeguBuffer,
    NeguCompiledCapabilities, NeguContextCapabilities, NeguEngineConfig, NeguEngineConfigV10,
    NeguErrorInfo, NeguHeapStats, NeguHostFinalizerFn, NeguHostObjectOps, NeguInstalledProgram,
    NeguPropertyId, NeguRef, NeguStatus, NeguTypedArrayInfo, NeguTypedArrayKind, NeguValue,
    NeguValueKind, VERSION_CSTR, ffi_guard, map_error, status_to_vm_error,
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

struct ActiveOpsGuard<'a>(&'a Cell<u32>);

impl<'a> ActiveOpsGuard<'a> {
    fn new(slot: &'a Cell<u32>) -> Self {
        slot.set(slot.get().saturating_add(1));
        Self(slot)
    }
}

impl Drop for ActiveOpsGuard<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

fn run_host_finalizers(finalizers: Vec<Box<dyn FnOnce()>>) {
    for fin in finalizers {
        let _ = catch_unwind(AssertUnwindSafe(fin));
    }
}

/// Adquiere acceso exclusivo temporal al `VmContext` mediante el patrón baton
/// sin crear nunca `&mut ContextHandle` sobre el puntero externo.
fn with_vm<R>(
    handle: &ContextHandle,
    f: impl FnOnce(&mut VmContext) -> Result<R, NeguStatus>,
) -> Result<R, NeguStatus> {
    handle.check_thread()?;
    let _ops = ActiveOpsGuard::new(&handle.active_ops);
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
        let result = f(vm_ref);
        let finalizers = vm_ref.drain_host_object_releases();
        drop(guard);
        run_host_finalizers(finalizers);
        return result;
    }
    let boxed = handle.vm.take().ok_or(NeguStatus::InvalidArg)?;
    let mut guard = OwnedVmGuard {
        slot: &handle.vm,
        vm: Some(boxed),
    };
    let vm_ref = guard.vm.as_deref_mut().ok_or(NeguStatus::InvalidArg)?;
    let result = f(vm_ref);
    let finalizers = vm_ref.drain_host_object_releases();
    drop(guard);
    run_host_finalizers(finalizers);
    result
}

fn live_handle(ctx: *const ContextHandle) -> Result<std::rc::Rc<ContextHandle>, NeguStatus> {
    crate::state::lookup_context(ctx.addr())
}

macro_rules! context_or_return {
    ($ctx:expr) => {
        &match live_handle($ctx) {
            Ok(handle) => handle,
            Err(status) => return status,
        }
    };
}

fn report_error(
    handle: &ContextHandle,
    status: NeguStatus,
    kind: u32,
    message: &str,
) -> NeguStatus {
    handle.set_last_error(status, kind, true, message.to_string());
    status
}

fn map_vm_error(handle: &ContextHandle, err: negu_engine::VmError) -> NeguStatus {
    map_error(handle, Error::from(err))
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
                let handle = ContextHandle::new(Arc::clone(&eng.engine), vm);
                let token = match crate::state::register_context(handle) {
                    Ok(token) => token,
                    Err(status) => return status,
                };
                if write_out(out_ctx, ptr::without_provenance_mut(token)).is_err() {
                    crate::state::unregister_context(token);
                    return NeguStatus::InvalidArg;
                }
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
        let handle = context_or_return!(ctx);
        if let Err(status) = handle.validate_free() {
            return status;
        }
        crate::state::unregister_context(ctx.addr());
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
        // SAFETY: el llamador conserva el módulo no nulo durante la operación.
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
                let ctx_handle = live_handle(ctx_ptr).map_err(status_to_vm_error)?;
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
        // SAFETY: el llamador conserva el módulo no nulo durante la operación.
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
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
        let handle = context_or_return!(ctx);
        if let Err(status) = handle.check_thread() {
            return status;
        }
        handle.clear_last_error();
        NeguStatus::Ok
    })
}

// --- ABI 1.3.0: interoperabilidad nativa (objetos, arrays, funciones, refs y host) ---

use negu_engine::embed;
use negu_engine::{HostObjectOps, VmError};

fn host_vm_error(handle: &ContextHandle, status: NeguStatus) -> VmError {
    match status {
        NeguStatus::Oom => VmError::OutOfMemory,
        NeguStatus::BudgetExceeded => VmError::BudgetExceeded,
        NeguStatus::StackOverflow => VmError::StackOverflow,
        NeguStatus::Interrupted => VmError::Interrupted,
        NeguStatus::JobQueueFull => VmError::JobQueueFull,
        NeguStatus::ModuleLimit => VmError::ModuleLimitExceeded,
        NeguStatus::NonResumable => VmError::NonResumable("callback nativo no reanudable"),
        NeguStatus::Exception | NeguStatus::Panic => VmError::UncaughtException {
            name: String::from("Error"),
            message: {
                let msg = handle.last_error_copy();
                if msg.is_empty() {
                    String::from("Excepción originada en callback nativo del host.")
                } else {
                    msg
                }
            },
            stack: String::new(),
        },
        _ => VmError::TypeError,
    }
}

fn make_host_finalizer(
    finalizer: NeguHostFinalizerFn,
    data_addr: usize,
) -> Option<Box<dyn FnOnce()>> {
    finalizer.map(|cb| {
        Box::new(move || {
            let _ = catch_unwind(AssertUnwindSafe(|| cb(data_addr as *mut c_void)));
        }) as Box<dyn FnOnce()>
    })
}

fn build_host_ops(ops: NeguHostObjectOps, ctx_addr: usize, data_addr: usize) -> HostObjectOps {
    let get = ops.get.map(|cb| {
        Box::new(
            move |vm: &mut VmContext,
                  _receiver: Value,
                  key: Value|
                  -> Result<Option<Value>, VmError> {
                let ctx_ptr = ctx_addr as *mut ContextHandle;
                let handle = &live_handle(ctx_ptr).map_err(status_to_vm_error)?;
                let prev = handle.active_vm.replace(vm as *mut VmContext);
                let guard = ActiveVmGuard {
                    slot: &handle.active_vm,
                    ptr: prev,
                };
                let mut out = NeguValue::UNDEFINED;
                let status = cb(
                    ctx_ptr,
                    data_addr as *mut c_void,
                    NeguValue::from_value(key),
                    &mut out,
                );
                drop(guard);
                if status == NeguStatus::Ok {
                    let v = out.to_value().ok_or(VmError::TypeError)?;
                    vm.validate_value(v)?;
                    Ok(Some(v))
                } else if status == NeguStatus::NotFound {
                    Ok(None)
                } else {
                    Err(host_vm_error(handle, status))
                }
            },
        ) as Box<negu_engine::HostGetFn>
    });
    let set = ops.set.map(|cb| {
        Box::new(
            move |vm: &mut VmContext,
                  _receiver: Value,
                  key: Value,
                  value: Value|
                  -> Result<Option<bool>, VmError> {
                let ctx_ptr = ctx_addr as *mut ContextHandle;
                let handle = &live_handle(ctx_ptr).map_err(status_to_vm_error)?;
                let prev = handle.active_vm.replace(vm as *mut VmContext);
                let guard = ActiveVmGuard {
                    slot: &handle.active_vm,
                    ptr: prev,
                };
                let status = cb(
                    ctx_ptr,
                    data_addr as *mut c_void,
                    NeguValue::from_value(key),
                    NeguValue::from_value(value),
                );
                drop(guard);
                match status {
                    NeguStatus::Ok => Ok(Some(true)),
                    NeguStatus::NotFound => Ok(None),
                    NeguStatus::WriteRejected | NeguStatus::Type => Ok(Some(false)),
                    _ => Err(host_vm_error(handle, status)),
                }
            },
        ) as Box<negu_engine::HostSetFn>
    });
    let has = ops.has.map(|cb| {
        Box::new(
            move |vm: &mut VmContext,
                  _receiver: Value,
                  key: Value,
                  _own_only: bool|
                  -> Result<Option<bool>, VmError> {
                let ctx_ptr = ctx_addr as *mut ContextHandle;
                let handle = &live_handle(ctx_ptr).map_err(status_to_vm_error)?;
                let prev = handle.active_vm.replace(vm as *mut VmContext);
                let guard = ActiveVmGuard {
                    slot: &handle.active_vm,
                    ptr: prev,
                };
                let status = cb(
                    ctx_ptr,
                    data_addr as *mut c_void,
                    NeguValue::from_value(key),
                );
                drop(guard);
                match status {
                    NeguStatus::Ok => Ok(Some(true)),
                    NeguStatus::NotFound => Ok(None),
                    _ => Err(host_vm_error(handle, status)),
                }
            },
        ) as Box<negu_engine::HostHasFn>
    });
    let delete = ops.delete.map(|cb| {
        Box::new(
            move |vm: &mut VmContext,
                  _receiver: Value,
                  key: Value|
                  -> Result<Option<bool>, VmError> {
                let ctx_ptr = ctx_addr as *mut ContextHandle;
                let handle = &live_handle(ctx_ptr).map_err(status_to_vm_error)?;
                let prev = handle.active_vm.replace(vm as *mut VmContext);
                let guard = ActiveVmGuard {
                    slot: &handle.active_vm,
                    ptr: prev,
                };
                let status = cb(
                    ctx_ptr,
                    data_addr as *mut c_void,
                    NeguValue::from_value(key),
                );
                drop(guard);
                match status {
                    NeguStatus::Ok => Ok(Some(true)),
                    NeguStatus::NotFound => Ok(None),
                    NeguStatus::WriteRejected | NeguStatus::Type => Ok(Some(false)),
                    _ => Err(host_vm_error(handle, status)),
                }
            },
        ) as Box<negu_engine::HostDeleteFn>
    });
    let keys = ops.keys.map(|cb| {
        Box::new(
            move |vm: &mut VmContext,
                  _receiver: Value,
                  flags: u32|
                  -> Result<Option<Value>, VmError> {
                let ctx_ptr = ctx_addr as *mut ContextHandle;
                let handle = &live_handle(ctx_ptr).map_err(status_to_vm_error)?;
                let prev = handle.active_vm.replace(vm as *mut VmContext);
                let guard = ActiveVmGuard {
                    slot: &handle.active_vm,
                    ptr: prev,
                };
                let mut out = NeguValue::UNDEFINED;
                let status = cb(ctx_ptr, data_addr as *mut c_void, flags, &mut out);
                drop(guard);
                if status == NeguStatus::Ok {
                    let v = out.to_value().ok_or(VmError::TypeError)?;
                    vm.validate_value(v)?;
                    Ok(Some(v))
                } else if status == NeguStatus::NotFound {
                    Ok(None)
                } else {
                    Err(host_vm_error(handle, status))
                }
            },
        ) as Box<negu_engine::HostKeysFn>
    });
    HostObjectOps {
        get,
        set,
        has,
        delete,
        keys,
        call: None,
    }
}

fn build_host_call_ops(
    callback: extern "C" fn(
        ctx: *mut ContextHandle,
        this_val: NeguValue,
        args: *const NeguValue,
        argc: usize,
        user_data: *mut c_void,
        out_result: *mut NeguValue,
    ) -> NeguStatus,
    ctx_addr: usize,
    data_addr: usize,
) -> HostObjectOps {
    let call = Some(Box::new(
        move |vm: &mut VmContext,
              this_val: Value,
              args: &[Value],
              _is_construct: bool,
              _new_target: Value|
              -> Result<Value, VmError> {
            let ctx_ptr = ctx_addr as *mut ContextHandle;
            let handle = &live_handle(ctx_ptr).map_err(status_to_vm_error)?;
            let prev = handle.active_vm.replace(vm as *mut VmContext);
            let guard = ActiveVmGuard {
                slot: &handle.active_vm,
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
            let status = callback(
                ctx_ptr,
                NeguValue::from_value(this_val),
                c_args.as_ptr(),
                c_args.len(),
                data_addr as *mut c_void,
                &mut out_val,
            );
            drop(guard);
            if status != NeguStatus::Ok {
                return Err(host_vm_error(handle, status));
            }
            let val = out_val.to_value().ok_or(VmError::TypeError)?;
            vm.validate_value(val)?;
            Ok(val)
        },
    ) as Box<negu_engine::HostCallFn>);
    HostObjectOps {
        get: None,
        set: None,
        has: None,
        delete: None,
        keys: None,
        call,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_new(
    ctx: *mut ContextHandle,
    out_object: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_object.is_null() {
            return NeguStatus::InvalidArg;
        }
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::object_new(vm).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(value) => {
                let _ = write_out(out_object, NeguValue::from_value(value));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_get(
    ctx: *mut ContextHandle,
    object: NeguValue,
    key: NeguValue,
    out_value: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_value.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(key_v) = key.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_get(vm, budget, obj, key_v).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(result) => {
                if result.found {
                    let _ = write_out(out_value, NeguValue::from_value(result.value));
                    NeguStatus::Ok
                } else {
                    report_error(
                        handle,
                        NeguStatus::NotFound,
                        crate::state::ERROR_KIND_NOT_FOUND,
                        "la propiedad no existe en el objeto (valor ausente).",
                    )
                }
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_set(
    ctx: *mut ContextHandle,
    object: NeguValue,
    key: NeguValue,
    value: NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(key_v) = key.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_set(vm, budget, obj, key_v, val)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(embed::SetOutcome::Accepted) => NeguStatus::Ok,
            Ok(embed::SetOutcome::Rejected) => report_error(
                handle,
                NeguStatus::WriteRejected,
                crate::state::ERROR_KIND_WRITE_REJECTED,
                "escritura de propiedad rechazada por la semántica ECMAScript.",
            ),
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_has(
    ctx: *mut ContextHandle,
    object: NeguValue,
    key: NeguValue,
    out_found: *mut bool,
) -> NeguStatus {
    object_has_impl(ctx, object, key, out_found, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_has_own(
    ctx: *mut ContextHandle,
    object: NeguValue,
    key: NeguValue,
    out_found: *mut bool,
) -> NeguStatus {
    object_has_impl(ctx, object, key, out_found, true)
}

fn object_has_impl(
    ctx: *mut ContextHandle,
    object: NeguValue,
    key: NeguValue,
    out_found: *mut bool,
    own_only: bool,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_found.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(key_v) = key.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_has(vm, budget, obj, key_v, own_only)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(found) => {
                let _ = write_out(out_found, found);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_delete(
    ctx: *mut ContextHandle,
    object: NeguValue,
    key: NeguValue,
    out_deleted: *mut bool,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_deleted.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(key_v) = key.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_delete(vm, budget, obj, key_v).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(deleted) => {
                let _ = write_out(out_deleted, deleted);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_keys(
    ctx: *mut ContextHandle,
    object: NeguValue,
    flags: u32,
    out_keys: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_keys.is_null() {
            return NeguStatus::InvalidArg;
        }
        if flags
            & !(embed::KEYS_INCLUDE_PROTOTYPE
                | embed::KEYS_INCLUDE_NON_ENUMERABLE
                | embed::KEYS_INCLUDE_SYMBOLS)
            != 0
        {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::object_keys(vm, budget, obj, flags).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(keys) => {
                let _ = write_out(out_keys, NeguValue::from_value(keys));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_get_prototype(
    ctx: *mut ContextHandle,
    object: NeguValue,
    out_proto: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_proto.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::prototype_get(vm, budget, obj).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(proto) => {
                let _ = write_out(out_proto, NeguValue::from_value(proto));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_set_prototype(
    ctx: *mut ContextHandle,
    object: NeguValue,
    proto: NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(proto_v) = proto.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::prototype_set(vm, budget, obj, proto_v).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(embed::SetOutcome::Accepted) => NeguStatus::Ok,
            Ok(embed::SetOutcome::Rejected) => report_error(
                handle,
                NeguStatus::WriteRejected,
                crate::state::ERROR_KIND_WRITE_REJECTED,
                "prototipo rechazado (ciclo o propuesta no válida).",
            ),
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_property_id_new(
    ctx: *mut ContextHandle,
    key: NeguValue,
    out_id: *mut NeguPropertyId,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_id.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(key_v) = key.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::key_atom_id(vm, key_v).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(atom) => {
                let _ = write_out(
                    out_id,
                    NeguPropertyId {
                        context_id: handle.context_id,
                        atom: atom.0,
                        reserved: 0,
                    },
                );
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

fn check_property_id(handle: &ContextHandle, id: NeguPropertyId) -> Result<AtomId, NeguStatus> {
    if id.context_id != handle.context_id {
        return Err(report_error(
            handle,
            NeguStatus::ContextMismatch,
            crate::state::ERROR_KIND_REFERENCE,
            "NeguPropertyId pertenece a otro contexto.",
        ));
    }
    Ok(AtomId(id.atom))
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_get_id(
    ctx: *mut ContextHandle,
    object: NeguValue,
    id: NeguPropertyId,
    out_value: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_value.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        let atom = match check_property_id(handle, id) {
            Ok(a) => a,
            Err(status) => return status,
        };
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_get_atom(vm, budget, obj, atom).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(result) => {
                if result.found {
                    let _ = write_out(out_value, NeguValue::from_value(result.value));
                    NeguStatus::Ok
                } else {
                    report_error(
                        handle,
                        NeguStatus::NotFound,
                        crate::state::ERROR_KIND_NOT_FOUND,
                        "la propiedad no existe en el objeto (valor ausente).",
                    )
                }
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_set_id(
    ctx: *mut ContextHandle,
    object: NeguValue,
    id: NeguPropertyId,
    value: NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        let atom = match check_property_id(handle, id) {
            Ok(a) => a,
            Err(status) => return status,
        };
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_set_atom(vm, budget, obj, atom, val)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(embed::SetOutcome::Accepted) => NeguStatus::Ok,
            Ok(embed::SetOutcome::Rejected) => report_error(
                handle,
                NeguStatus::WriteRejected,
                crate::state::ERROR_KIND_WRITE_REJECTED,
                "escritura de propiedad rechazada por la semántica ECMAScript.",
            ),
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_has_id(
    ctx: *mut ContextHandle,
    object: NeguValue,
    id: NeguPropertyId,
    out_found: *mut bool,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_found.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        let atom = match check_property_id(handle, id) {
            Ok(a) => a,
            Err(status) => return status,
        };
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_has_atom(vm, budget, obj, atom, false)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(found) => {
                let _ = write_out(out_found, found);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_object_delete_id(
    ctx: *mut ContextHandle,
    object: NeguValue,
    id: NeguPropertyId,
    out_deleted: *mut bool,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_deleted.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(obj) = object.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        let atom = match check_property_id(handle, id) {
            Ok(a) => a,
            Err(status) => return status,
        };
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::property_delete_atom(vm, budget, obj, atom)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(deleted) => {
                let _ = write_out(out_deleted, deleted);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_ref_new(
    ctx: *mut ContextHandle,
    value: NeguValue,
    out_ref: *mut NeguRef,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_ref.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::persistent_ref_new(vm, val).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok((slot, generation)) => {
                let _ = write_out(
                    out_ref,
                    NeguRef {
                        context_id: handle.context_id,
                        slot,
                        generation,
                    },
                );
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

fn check_ref(handle: &ContextHandle, reference: NeguRef) -> Result<(), NeguStatus> {
    if reference.context_id != handle.context_id {
        return Err(report_error(
            handle,
            NeguStatus::ContextMismatch,
            crate::state::ERROR_KIND_REFERENCE,
            "la referencia persistente pertenece a otro contexto.",
        ));
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_ref_get(
    ctx: *mut ContextHandle,
    reference: NeguRef,
    out_value: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_value.is_null() {
            return NeguStatus::InvalidArg;
        }
        let handle = context_or_return!(ctx);
        if let Err(status) = check_ref(handle, reference) {
            return status;
        }
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::persistent_ref_get(vm, reference.slot, reference.generation).ok_or_else(|| {
                report_error(
                    handle,
                    NeguStatus::StaleReference,
                    crate::state::ERROR_KIND_REFERENCE,
                    "referencia persistente retirada o generación inválida.",
                )
            })
        }) {
            Ok(value) => {
                let _ = write_out(out_value, NeguValue::from_value(value));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_ref_free(ctx: *mut ContextHandle, reference: NeguRef) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let handle = context_or_return!(ctx);
        if let Err(status) = check_ref(handle, reference) {
            return status;
        }
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            if embed::persistent_ref_free(vm, reference.slot, reference.generation) {
                Ok(())
            } else {
                Err(report_error(
                    handle,
                    NeguStatus::StaleReference,
                    crate::state::ERROR_KIND_REFERENCE,
                    "referencia persistente retirada o liberada dos veces.",
                ))
            }
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_array_new(
    ctx: *mut ContextHandle,
    length: usize,
    out_array: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_array.is_null() {
            return NeguStatus::InvalidArg;
        }
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::array_new(vm, length).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(array) => {
                let _ = write_out(out_array, NeguValue::from_value(array));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_array_length(
    ctx: *mut ContextHandle,
    array: NeguValue,
    out_length: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_length.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(arr) = array.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::array_length(vm, arr).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(len) => {
                let _ = write_out(out_length, len);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_array_get(
    ctx: *mut ContextHandle,
    array: NeguValue,
    index: usize,
    out_value: *mut NeguValue,
    out_present: *mut bool,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_value.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(arr) = array.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::array_get(vm, budget, arr, index).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(result) => {
                let _ = write_out(
                    out_value,
                    NeguValue::from_value(if result.found {
                        result.value
                    } else {
                        Value::UNDEFINED
                    }),
                );
                if !out_present.is_null() {
                    let _ = write_out(out_present, result.found);
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_array_set(
    ctx: *mut ContextHandle,
    array: NeguValue,
    index: usize,
    value: NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(arr) = array.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            embed::array_set(vm, budget, arr, index, val).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(embed::SetOutcome::Accepted) => NeguStatus::Ok,
            Ok(embed::SetOutcome::Rejected) => report_error(
                handle,
                NeguStatus::WriteRejected,
                crate::state::ERROR_KIND_WRITE_REJECTED,
                "escritura de índice de array rechazada.",
            ),
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_array_push(
    ctx: *mut ContextHandle,
    array: NeguValue,
    value: NeguValue,
    out_length: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(arr) = array.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            let len = embed::array_length(vm, arr).map_err(|err| map_vm_error(handle, err))?;
            match embed::array_set(vm, handle.engine.instruction_budget(), arr, len, val)
                .map_err(|err| map_vm_error(handle, err))?
            {
                embed::SetOutcome::Accepted => Ok(len + 1),
                embed::SetOutcome::Rejected => Err(report_error(
                    handle,
                    NeguStatus::WriteRejected,
                    crate::state::ERROR_KIND_WRITE_REJECTED,
                    "No se puede ampliar el array.",
                )),
            }
        }) {
            Ok(len) => {
                if !out_length.is_null() {
                    let _ = write_out(out_length, len);
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_function_new(
    ctx: *mut ContextHandle,
    name: *const c_char,
    name_len: usize,
    arity: u8,
    callback: NeguNativeFn,
    user_data: *mut c_void,
    finalizer: NeguFinalizerFn,
    out_function: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let data_addr = user_data as usize;
        let result = (|| -> Result<(), NeguStatus> {
            if out_function.is_null() {
                return Err(NeguStatus::InvalidArg);
            }
            let Some(cb_fn) = callback else {
                return Err(NeguStatus::InvalidArg);
            };
            let name_text = read_utf8(name, name_len)?.to_string();
            let handle = &live_handle(ctx)?;
            handle.clear_last_error();
            let token = handle.allocate_host_token();
            let ctx_addr = ctx as usize;
            let ops = build_host_call_ops(cb_fn, ctx_addr, data_addr);
            let fin = make_host_finalizer(finalizer, data_addr);
            let value = with_vm(handle, |vm| {
                embed::host_function_new(vm, &name_text, arity, token, data_addr, ops, fin)
                    .map_err(|err| map_vm_error(handle, err))
            })?;
            let _ = write_out(out_function, NeguValue::from_value(value));
            Ok(())
        })();
        match result {
            Ok(()) => NeguStatus::Ok,
            Err(status) => {
                if let Some(f) = finalizer {
                    let _ = catch_unwind(AssertUnwindSafe(|| f(data_addr as *mut c_void)));
                }
                status
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_value_is_callable(
    ctx: *mut ContextHandle,
    value: NeguValue,
    out_callable: *mut bool,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_callable.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            vm.validate_value(val)
                .map_err(|err| map_vm_error(handle, err))?;
            Ok(embed::value_is_callable(vm, val))
        }) {
            Ok(callable) => {
                let _ = write_out(out_callable, callable);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_call_method(
    ctx: *mut ContextHandle,
    receiver: NeguValue,
    key: NeguValue,
    args: *const NeguValue,
    argc: usize,
    out_result: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(recv) = receiver.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let Some(key_v) = key.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let raw_args = match read_values(args, argc) {
            Ok(v) => v,
            Err(status) => return status,
        };
        let mut arg_vals = Vec::with_capacity(raw_args.len());
        for raw in raw_args {
            let Some(v) = raw.to_value() else {
                return NeguStatus::InvalidArg;
            };
            arg_vals.push(v);
        }
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            let scope = vm.roots.open_scope();
            vm.roots.push(recv);
            vm.roots.push(key_v);
            for &a in &arg_vals {
                vm.roots.push(a);
            }
            let result = (|| -> Result<Value, NeguStatus> {
                let get = embed::property_get(vm, budget, recv, key_v)
                    .map_err(|err| map_vm_error(handle, err))?;
                if !get.found {
                    return Err(report_error(
                        handle,
                        NeguStatus::NotFound,
                        crate::state::ERROR_KIND_NOT_FOUND,
                        "método inexistente en el receptor.",
                    ));
                }
                if !embed::value_is_callable(vm, get.value) {
                    return Err(report_error(
                        handle,
                        NeguStatus::NotCallable,
                        crate::state::ERROR_KIND_NOT_CALLABLE,
                        "la propiedad no es invocable.",
                    ));
                }
                vm.roots.push(get.value);
                handle
                    .engine
                    .call_function(vm, get.value, recv, &arg_vals)
                    .map_err(|err| map_error(handle, err))
            })();
            vm.roots.close_scope(scope);
            result
        }) {
            Ok(value) => {
                if !out_result.is_null() {
                    let _ = write_out(out_result, NeguValue::from_value(value));
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_construct(
    ctx: *mut ContextHandle,
    callee: NeguValue,
    args: *const NeguValue,
    argc: usize,
    out_result: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(callee_v) = callee.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let raw_args = match read_values(args, argc) {
            Ok(v) => v,
            Err(status) => return status,
        };
        let mut arg_vals = Vec::with_capacity(raw_args.len());
        for raw in raw_args {
            let Some(v) = raw.to_value() else {
                return NeguStatus::InvalidArg;
            };
            arg_vals.push(v);
        }
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let budget = handle.engine.instruction_budget();
        match with_vm(handle, |vm| {
            vm.validate_value(callee_v)
                .map_err(|err| map_vm_error(handle, err))?;
            for &a in &arg_vals {
                vm.validate_value(a)
                    .map_err(|err| map_vm_error(handle, err))?;
            }
            if !embed::value_is_callable(vm, callee_v)
                || !embed::value_is_constructable(vm, callee_v)
            {
                return Err(report_error(
                    handle,
                    NeguStatus::NotConstructable,
                    crate::state::ERROR_KIND_NOT_CONSTRUCTABLE,
                    "el valor no admite construcción con new.",
                ));
            }
            embed::construct(vm, budget, callee_v, &arg_vals)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(value) => {
                if !out_result.is_null() {
                    let _ = write_out(out_result, NeguValue::from_value(value));
                }
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_arraybuffer_new(
    ctx: *mut ContextHandle,
    byte_length: usize,
    out_buffer: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_buffer.is_null() {
            return NeguStatus::InvalidArg;
        }
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::arraybuffer_new(vm, byte_length).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(buffer) => {
                let _ = write_out(out_buffer, NeguValue::from_value(buffer));
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_arraybuffer_size(
    ctx: *mut ContextHandle,
    buffer: NeguValue,
    out_size: *mut usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_size.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(buf) = buffer.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::arraybuffer_size(vm, buf).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(size) => {
                let _ = write_out(out_size, size);
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_arraybuffer_read(
    ctx: *mut ContextHandle,
    buffer: NeguValue,
    offset: usize,
    dst: *mut u8,
    len: usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(buf) = buffer.to_value() else {
            return NeguStatus::InvalidArg;
        };
        if len > 0 && dst.is_null() {
            return NeguStatus::InvalidArg;
        }
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let end = match offset.checked_add(len) {
            Some(end) => end,
            None => {
                return report_error(
                    handle,
                    NeguStatus::OutOfBounds,
                    crate::state::ERROR_KIND_OUT_OF_BOUNDS,
                    "desbordamiento de desplazamiento más longitud.",
                );
            }
        };
        let slice = if len == 0 {
            &mut [][..]
        } else {
            // SAFETY: el llamador C garantiza `dst` válido para `len` bytes.
            unsafe { slice::from_raw_parts_mut(dst, len) }
        };
        match with_vm(handle, |vm| {
            let size = embed::arraybuffer_size(vm, buf).map_err(|err| map_vm_error(handle, err))?;
            if end > size {
                return Err(report_error(
                    handle,
                    NeguStatus::OutOfBounds,
                    crate::state::ERROR_KIND_OUT_OF_BOUNDS,
                    "lectura fuera de los límites del ArrayBuffer.",
                ));
            }
            embed::arraybuffer_read(vm, buf, offset, slice).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_arraybuffer_write(
    ctx: *mut ContextHandle,
    buffer: NeguValue,
    offset: usize,
    src: *const u8,
    len: usize,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let Some(buf) = buffer.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let source = match read_bytes(src, len) {
            Ok(s) => s,
            Err(status) => return status,
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let end = match offset.checked_add(len) {
            Some(end) => end,
            None => {
                return report_error(
                    handle,
                    NeguStatus::OutOfBounds,
                    crate::state::ERROR_KIND_OUT_OF_BOUNDS,
                    "desbordamiento de desplazamiento más longitud.",
                );
            }
        };
        match with_vm(handle, |vm| {
            let size = embed::arraybuffer_size(vm, buf).map_err(|err| map_vm_error(handle, err))?;
            if end > size {
                return Err(report_error(
                    handle,
                    NeguStatus::OutOfBounds,
                    crate::state::ERROR_KIND_OUT_OF_BOUNDS,
                    "escritura fuera de los límites del ArrayBuffer.",
                ));
            }
            embed::arraybuffer_write(vm, buf, offset, source)
                .map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(()) => NeguStatus::Ok,
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_typedarray_info(
    ctx: *mut ContextHandle,
    value: NeguValue,
    out_info: *mut NeguTypedArrayInfo,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_info.is_null() {
            return NeguStatus::InvalidArg;
        }
        // SAFETY: `out_info` no es nulo y se lee solo el campo inicial común.
        let struct_size = unsafe { ptr::read(out_info.cast::<u32>()) } as usize;
        if struct_size != core::mem::size_of::<NeguTypedArrayInfo>() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        match with_vm(handle, |vm| {
            embed::typedarray_info(vm, val).map_err(|err| map_vm_error(handle, err))
        }) {
            Ok(info) => {
                let _ = write_out(
                    out_info,
                    NeguTypedArrayInfo {
                        struct_size: core::mem::size_of::<NeguTypedArrayInfo>() as u32,
                        kind: NeguTypedArrayKind::from_engine(info.kind) as u32,
                        byte_offset: info.byte_offset,
                        byte_length: info.byte_length,
                        length: info.length,
                        element_size: info.element_size,
                        buffer: NeguValue::from_value(info.buffer),
                        detached: false,
                        reserved: [0; 7],
                    },
                );
                NeguStatus::Ok
            }
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_host_object_new(
    ctx: *mut ContextHandle,
    type_id: u64,
    data: *mut c_void,
    ops: *const NeguHostObjectOps,
    out_object: *mut NeguValue,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        let data_addr = data as usize;
        let mut finalizer: NeguHostFinalizerFn = None;
        let result = (|| -> Result<(), NeguStatus> {
            let copied_ops = if ops.is_null() {
                NeguHostObjectOps {
                    struct_size: core::mem::size_of::<NeguHostObjectOps>() as u32,
                    reserved: 0,
                    get: None,
                    set: None,
                    has: None,
                    delete: None,
                    keys: None,
                    finalizer: None,
                }
            } else {
                // SAFETY: `ops` no es nulo; se valida `struct_size` antes de copiar.
                let struct_size = unsafe { ptr::read(ops.cast::<u32>()) } as usize;
                if struct_size != core::mem::size_of::<NeguHostObjectOps>() {
                    return Err(NeguStatus::InvalidArg);
                }
                // SAFETY: el tamaño coincide con `NeguHostObjectOps`.
                unsafe { *ops }
            };
            finalizer = copied_ops.finalizer;
            if out_object.is_null() {
                return Err(NeguStatus::InvalidArg);
            }
            let handle = &live_handle(ctx)?;
            handle.clear_last_error();
            let token = handle.allocate_host_token();
            let ctx_addr = ctx as usize;
            let vm_ops = build_host_ops(copied_ops, ctx_addr, data_addr);
            let fin = make_host_finalizer(copied_ops.finalizer, data_addr);
            let value = with_vm(handle, |vm| {
                embed::host_object_new(vm, type_id, token, data_addr, vm_ops, fin)
                    .map_err(|err| map_vm_error(handle, err))
            })?;
            let _ = write_out(out_object, NeguValue::from_value(value));
            Ok(())
        })();
        match result {
            Ok(()) => NeguStatus::Ok,
            Err(status) => {
                if let Some(f) = finalizer {
                    let _ = catch_unwind(AssertUnwindSafe(|| f(data_addr as *mut c_void)));
                }
                status
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_host_object_get_data(
    ctx: *mut ContextHandle,
    value: NeguValue,
    expected_type_id: u64,
    out_data: *mut *mut c_void,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_data.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let mut found = None;
        match with_vm(handle, |vm| {
            found = embed::host_object_data(vm, val, expected_type_id);
            Ok(())
        }) {
            Ok(()) => match found {
                Some(data) => {
                    let _ = write_out(out_data, data as *mut c_void);
                    NeguStatus::Ok
                }
                None => report_error(
                    handle,
                    NeguStatus::Type,
                    crate::state::ERROR_KIND_TYPE,
                    "el valor no es un objeto del host del tipo esperado en este contexto.",
                ),
            },
            Err(status) => status,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn negu_host_object_type(
    ctx: *mut ContextHandle,
    value: NeguValue,
    out_type_id: *mut u64,
) -> NeguStatus {
    ffi_guard(NeguStatus::Panic, || {
        if out_type_id.is_null() {
            return NeguStatus::InvalidArg;
        }
        let Some(val) = value.to_value() else {
            return NeguStatus::InvalidArg;
        };
        let handle = context_or_return!(ctx);
        handle.clear_last_error();
        let mut found = None;
        match with_vm(handle, |vm| {
            found = embed::host_object_type(vm, val);
            Ok(())
        }) {
            Ok(()) => match found {
                Some(type_id) => {
                    let _ = write_out(out_type_id, type_id);
                    NeguStatus::Ok
                }
                None => report_error(
                    handle,
                    NeguStatus::Type,
                    crate::state::ERROR_KIND_TYPE,
                    "el valor no es un objeto del host.",
                ),
            },
            Err(status) => status,
        }
    })
}
