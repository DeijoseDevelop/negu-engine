//! Frontera ABI C (`extern "C"`) y enraizamiento GC para `negu-aot-rt`.
//!
//! Este es el ÚNICO archivo de `backends/negu-aot/` donde se permite `unsafe`.
//! Cada bloque documenta su invariante en un comentario `// SAFETY:`.
//!
//! Precondición común de los símbolos `negu_aot_rt_*`: `state` apunta al
//! `AotState` vivo del hilo actual durante `negu_aot_main_entry`, y cualquier
//! puntero de salida/slice (`out`, `frame`, `regs_ptr`, `args_ptr`) es válido
//! para su longitud declarada.
#![allow(unsafe_code, clippy::missing_safety_doc)]

use std::cell::Cell;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use negu_bytecode::{decode_and_verify, fn_flags, op};
use negu_engine::{Engine, Error, ExecutionTier};
use negu_gc::{FunctionTarget, ObjectKind, Tracer};
use negu_runtime::{INLINE_SLOTS, JsErrorKind, ObjectHandle, Value, format_number_js};
use negu_vm::{AotCallOutcome, AotDispatcher, AotRootTracer, VmContext, VmError, aot};

use crate::{
    AOT_MOTOR_ERR, AOT_OK, AOT_THROWN, AotFnEntry, AotFrame, AotNativeFn, AotRtHeader, GlobalIcSlot,
};

const DEFAULT_BUDGET: usize = 500_000_000;

/// Estado por instancia mantenido vivo durante todo `negu_aot_main_entry`.
/// `header` es siempre el primer campo (`offset == 0`).
#[repr(C)]
pub struct AotState {
    pub header: AotRtHeader,
    ctx: *mut VmContext,
    mod_id: u32,
    last_thrown: u64,
    last_err: Option<VmError>,
    fn_table: Vec<Option<AotNativeFn>>,
    global_ic: Box<[GlobalIcSlot]>,
}

struct NativeRootTracer {
    top_frame: *const Cell<*mut AotFrame>,
}

impl AotRootTracer for NativeRootTracer {
    fn trace_roots(&self, tracer: &mut Tracer<'_>) {
        // SAFETY: `top_frame` apunta a `AotState.header.top_frame`, vivo durante
        // toda la llamada a `negu_aot_main_entry` y limpiado con `clear_aot_hooks`
        // antes de liberar `AotState`. Cada nodo `AotFrame` reside en la pila
        // nativa del hilo activo y se desenlaza al salir de su función.
        unsafe {
            let mut cur = (*self.top_frame).get();
            while !cur.is_null() {
                let frame = &*cur;
                if let Some(v) = Value::from_raw_bits_checked(frame.closure_bits) {
                    tracer.mark_value(v);
                }
                if let Some(v) = Value::from_raw_bits_checked(frame.this_bits) {
                    tracer.mark_value(v);
                }
                if !frame.regs.is_null() && frame.len > 0 {
                    let regs = slice::from_raw_parts(frame.regs, frame.len as usize);
                    for &bits in regs {
                        if let Some(v) = Value::from_raw_bits_checked(bits) {
                            tracer.mark_value(v);
                        }
                    }
                }
                cur = frame.prev;
            }
        }
    }
}

struct NativeDispatcher {
    state: *mut AotState,
}

impl AotDispatcher for NativeDispatcher {
    fn invoke(
        &self,
        ctx: &mut VmContext,
        mod_id: u32,
        fn_idx: u32,
        closure: Option<ObjectHandle>,
        this_val: Value,
        args: &[Value],
        budget: &mut usize,
    ) -> Option<AotCallOutcome> {
        // SAFETY: `self.state` es válido durante toda la ejecución de
        // `negu_aot_main_entry` en el mismo hilo; `prev_ctx` y `prev_budget`
        // se restauran antes de devolver el control a `negu-vm`.
        unsafe {
            if (*self.state).mod_id != mod_id {
                return None;
            }
            let func = (*self.state)
                .fn_table
                .as_slice()
                .get(fn_idx as usize)
                .and_then(|o| *o)?;
            let prev_ctx = (*self.state).ctx;
            let prev_budget = (*self.state).header.budget;
            let prev_thrown = (*self.state).last_thrown;
            (*self.state).ctx = ctx as *mut VmContext;
            (*self.state).header.budget = *budget;
            refresh_global_header(self.state);
            let arg_bits: Vec<u64> = args.iter().map(|v| v.raw_bits()).collect();
            let cl_bits = closure
                .map(|h| Value::from_object(h).raw_bits())
                .unwrap_or(Value::UNDEFINED.raw_bits());
            let mut out_ret = Value::UNDEFINED.raw_bits();
            let st = func(
                self.state,
                cl_bits,
                this_val.raw_bits(),
                arg_bits.as_ptr(),
                arg_bits.len() as u32,
                &mut out_ret,
            );
            *budget = (*self.state).header.budget;
            let thrown = (*self.state).last_thrown;
            let motor_err = (*self.state).last_err.take();
            (*self.state).last_thrown = prev_thrown;
            (*self.state).ctx = prev_ctx;
            (*self.state).header.budget = prev_budget;
            refresh_global_header(self.state);
            Some(match st {
                AOT_OK => AotCallOutcome::Ok(
                    Value::from_raw_bits_checked(out_ret).unwrap_or(Value::UNDEFINED),
                ),
                AOT_THROWN => AotCallOutcome::Thrown(
                    Value::from_raw_bits_checked(thrown).unwrap_or(Value::UNDEFINED),
                ),
                _ => AotCallOutcome::MotorErr(motor_err.unwrap_or(VmError::TypeError)),
            })
        }
    }
}

#[inline]
unsafe fn refresh_global_header(state: *mut AotState) {
    // SAFETY: se ejecuta tras cualquier operación mutable sobre `VmContext`
    // en el hilo activo; `Value` es `#[repr(transparent)]` sobre `u64` y el GC
    // mark-and-sweep de `negu-gc` no es generacional ni relocaliza `overflow`.
    // Cualquier cambio de shape o realojamiento de `overflow` se refleja aquí.
    unsafe {
        if (*state).ctx.is_null() {
            (*state).header.global_shape = 0;
            (*state).header.global_ovf_len = 0;
            (*state).header.global_ovf_ptr = core::ptr::null_mut();
            return;
        }
        let ctx = &mut *(*state).ctx;
        let g = ctx.intrinsics.global_obj;
        let fast_global = ctx
            .heap
            .get_object(g)
            .ok()
            .filter(|o| o.shape.0 != 0)
            .is_some_and(|o| {
                ctx.heap
                    .shapes
                    .get(o.shape)
                    .is_some_and(|s| !s.is_dictionary)
            });
        if fast_global
            && let Ok(obj) = ctx.heap.get_object_mut(g)
            && let Some(ovf) = obj.overflow.as_deref_mut()
        {
            (*state).header.global_shape = obj.shape.0;
            (*state).header.global_ovf_len = ovf.len() as u32;
            (*state).header.global_ovf_ptr = ovf.as_mut_ptr().cast::<u64>();
        } else {
            (*state).header.global_shape = 0;
            (*state).header.global_ovf_len = 0;
            (*state).header.global_ovf_ptr = core::ptr::null_mut();
        }
    }
}

#[inline]
unsafe fn populate_global_ic(state: *mut AotState, atom_idx: u32) {
    // SAFETY: `state` y `(*state).ctx` son válidos y `refresh_global_header`
    // acaba de actualizar `global_shape`/`global_ovf_len` tras la llamada.
    unsafe {
        let g_shape = (*state).header.global_shape;
        let ovf_len = (*state).header.global_ovf_len as usize;
        if g_shape == 0 || ovf_len == 0 {
            return;
        }
        let ctx = &*(*state).ctx;
        let Some(atom) = ctx
            .modules
            .get((*state).mod_id as usize)
            .and_then(|m| m.atom_map.get(atom_idx as usize))
            .copied()
        else {
            return;
        };
        let g = ctx.intrinsics.global_obj;
        let Ok(obj) = ctx.heap.get_object(g) else {
            return;
        };
        if obj.shape.0 != g_shape {
            return;
        }
        let Some(shape) = ctx.heap.shapes.get(obj.shape) else {
            return;
        };
        if shape.is_dictionary {
            return;
        }
        let Some(desc) = shape.lookup(atom) else {
            return;
        };
        if desc.attrs.is_accessor() {
            return;
        }
        let slot = desc.slot as usize;
        if slot < INLINE_SLOTS {
            return;
        }
        let ovf_idx = slot - INLINE_SLOTS;
        if ovf_idx >= ovf_len {
            return;
        }
        let ic_slice = &mut *(*state).global_ic;
        if let Some(entry) = ic_slice.get_mut(atom_idx as usize) {
            entry.load_shape = g_shape;
            entry.store_shape = if desc.attrs.is_writable() { g_shape } else { 0 };
            entry.ovf_slot = ovf_idx as u32;
        }
    }
}

#[inline]
unsafe fn store_outcome(state: *mut AotState, out: *mut u64, outcome: AotCallOutcome) -> i32 {
    // SAFETY: el llamador garantiza que `state` y `out` son válidos en el hilo actual.
    unsafe {
        let status = match outcome {
            AotCallOutcome::Ok(v) => {
                if !out.is_null() {
                    *out = v.raw_bits();
                }
                AOT_OK
            }
            AotCallOutcome::Thrown(exc) => {
                (*state).last_thrown = exc.raw_bits();
                AOT_THROWN
            }
            AotCallOutcome::MotorErr(e) => {
                (*state).last_err = Some(e);
                AOT_MOTOR_ERR
            }
        };
        refresh_global_header(state);
        status
    }
}

#[inline]
unsafe fn ctx_mut<'a>(state: *mut AotState) -> &'a mut VmContext {
    // SAFETY: `state` y `(*state).ctx` permanecen válidos durante la llamada runtime.
    unsafe { &mut *(*state).ctx }
}

#[inline]
unsafe fn val(bits: u64) -> Value {
    if bits == Value::HOLE.raw_bits() {
        Value::HOLE
    } else if bits == Value::UNINITIALIZED.raw_bits() {
        Value::UNINITIALIZED
    } else {
        Value::from_raw_bits_checked(bits).unwrap_or(Value::UNDEFINED)
    }
}

#[inline]
unsafe fn cur_closure(state: *mut AotState) -> Option<ObjectHandle> {
    // SAFETY: `top_frame` apunta al marco actual en la pila nativa o es nulo.
    unsafe {
        let top = (*state).header.top_frame.get();
        if top.is_null() {
            None
        } else {
            Value::from_raw_bits_checked((*top).closure_bits).and_then(|v| v.as_object())
        }
    }
}

#[inline]
unsafe fn cur_this(state: *mut AotState) -> Value {
    // SAFETY: `top_frame` apunta al marco actual en la pila nativa o es nulo.
    unsafe {
        let top = (*state).header.top_frame.get();
        if top.is_null() {
            Value::UNDEFINED
        } else {
            val((*top).this_bits)
        }
    }
}

fn parse_size_bytes(raw: &str) -> Result<usize, String> {
    let s = raw.trim();
    if let Some(n) = s.strip_suffix(['M', 'm']) {
        n.parse::<usize>()
            .ok()
            .and_then(|v| v.checked_mul(1024 * 1024))
            .ok_or_else(|| format!("tamaño inválido: {raw}"))
    } else if let Some(n) = s.strip_suffix(['K', 'k']) {
        n.parse::<usize>()
            .ok()
            .and_then(|v| v.checked_mul(1024))
            .ok_or_else(|| format!("tamaño inválido: {raw}"))
    } else {
        s.parse::<usize>()
            .map_err(|_| format!("tamaño inválido: {raw}"))
    }
}

fn format_number(n: f64) -> String {
    format_number_js(n)
}

fn format_vm_error(err: &VmError) -> String {
    match err {
        VmError::BudgetExceeded => "presupuesto de instrucciones agotado".into(),
        VmError::StackOverflow => "desbordamiento de pila de llamadas".into(),
        VmError::Interrupted => "ejecución interrumpida".into(),
        VmError::NonResumable(reason) => format!("contexto no reanudable: {reason}"),
        VmError::JobQueueFull => "cola de microtareas llena".into(),
        VmError::ModuleLimitExceeded => "límite de módulos alcanzado".into(),
        VmError::TypeError => "TypeError".into(),
        VmError::InvalidBytecode => "bytecode inválido".into(),
        VmError::InvalidProgram => "programa instalado inválido".into(),
        VmError::OutOfMemory => "límite de memoria del heap agotado".into(),
        VmError::UncaughtException {
            name,
            message,
            stack,
        } => {
            if stack.is_empty() {
                format!("{name}: {message}")
            } else {
                format!("{name}: {message}\n{stack}")
            }
        }
    }
}

fn run_main_inner(
    args: Vec<String>,
    nbc_bytes: &[u8],
    fn_entries: &[AotFnEntry],
) -> Result<(), String> {
    let mut budget = DEFAULT_BUDGET;
    let mut heap_limit: Option<usize> = None;
    let mut stack_limit: Option<usize> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--budget" => {
                let v = args.get(i + 1).ok_or("falta valor para --budget")?;
                budget = v
                    .parse::<usize>()
                    .map_err(|_| format!("presupuesto inválido: {v}"))?;
                i += 2;
            }
            "--heap-limit" => {
                let v = args.get(i + 1).ok_or("falta valor para --heap-limit")?;
                heap_limit = Some(parse_size_bytes(v)?);
                i += 2;
            }
            "--stack-limit" => {
                let v = args.get(i + 1).ok_or("falta valor para --stack-limit")?;
                stack_limit = Some(
                    v.parse::<usize>()
                        .map_err(|_| format!("límite de pila inválido: {v}"))?,
                );
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }

    let verified = Arc::new(decode_and_verify(nbc_bytes).map_err(|e| format!("{e:?}"))?);
    let mut builder = Engine::builder()
        .instruction_budget(budget)
        .execution_tier(ExecutionTier::T1);
    if let Some(hl) = heap_limit {
        builder = builder.heap_limit(hl);
    }
    if let Some(sl) = stack_limit {
        builder = builder.stack_limit(sl);
    }
    let engine = builder.build();
    let mut ctx = engine
        .create_context()
        .map_err(|e: Error| format!("{e:?}"))?;
    ctx.set_clock(Rc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }));
    let mut seed = 0u64;
    #[cfg(unix)]
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let mut buf = [0u8; 8];
        if f.read_exact(&mut buf).is_ok() {
            seed = u64::from_le_bytes(buf);
        }
    }
    if seed == 0 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15);
        seed = nanos ^ (std::process::id() as u64).rotate_left(32);
    }
    let rng_state = Cell::new(seed);
    ctx.set_random(Rc::new(move || {
        let mut z = rng_state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        rng_state.set(z);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }));

    let printed = Rc::new(Cell::new(false));
    let printed_flag = Rc::clone(&printed);
    Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            printed_flag.set(true);
            for (idx, &arg) in args.iter().enumerate() {
                if idx > 0 {
                    print!(" ");
                }
                print!("{}", ctx.format_value(arg));
            }
            println!();
            Ok(Value::UNDEFINED)
        }),
    )
    .map_err(|e: Error| format!("{e:?}"))?;

    let mod_id = ctx
        .load_module(Arc::clone(&verified))
        .map_err(|e| format_vm_error(&e))?;
    let entry_fn = verified.entry_fn();
    let mut fn_table = vec![None; verified.functions().len()];
    for entry in fn_entries {
        if let Some(slot) = fn_table.get_mut(entry.fn_idx as usize) {
            *slot = entry.func;
        }
    }

    let interrupt_dummy = AtomicBool::new(false);
    let global_ic = vec![GlobalIcSlot::default(); verified.atoms().len().max(1)].into_boxed_slice();
    let mut state = Box::new(AotState {
        header: AotRtHeader {
            budget,
            interrupt_ptr: &interrupt_dummy,
            top_frame: Cell::new(core::ptr::null_mut()),
            depth: 0,
            max_depth: stack_limit.unwrap_or(1024).min(u32::MAX as usize) as u32,
            global_shape: 0,
            global_ovf_len: 0,
            global_ovf_ptr: core::ptr::null_mut(),
            global_ic_ptr: core::ptr::null_mut(),
        },
        ctx: &mut ctx as *mut VmContext,
        mod_id,
        last_thrown: Value::UNDEFINED.raw_bits(),
        last_err: None,
        fn_table,
        global_ic,
    });
    state.header.global_ic_ptr = state.global_ic.as_mut_ptr();
    let state_ptr: *mut AotState = state.as_mut();
    // SAFETY: `state_ptr` apunta al `AotState` vivo en heap y `ctx` está vivo
    // durante toda la llamada a `run_main_inner`.
    unsafe {
        refresh_global_header(state_ptr);
    }
    // SAFETY: `state` vive en heap (`Box`) y los hooks se limpian antes de salir.
    let tracer = Rc::new(NativeRootTracer {
        top_frame: &state.header.top_frame,
    });
    let dispatcher = Rc::new(NativeDispatcher { state: state_ptr });
    ctx.set_aot_hooks(tracer, dispatcher);

    let global_this = Value::from_object(ctx.intrinsics.global_obj);
    let entry_outcome = if let Some(entry_native) =
        state.fn_table.get(entry_fn as usize).and_then(|o| *o)
    {
        let mut out_ret = Value::UNDEFINED.raw_bits();
        let st = entry_native(
            state_ptr,
            Value::UNDEFINED.raw_bits(),
            global_this.raw_bits(),
            core::ptr::null(),
            0,
            &mut out_ret,
        );
        match st {
            AOT_OK => AotCallOutcome::Ok(
                Value::from_raw_bits_checked(out_ret).unwrap_or(Value::UNDEFINED),
            ),
            AOT_THROWN => AotCallOutcome::Thrown(
                Value::from_raw_bits_checked(state.last_thrown).unwrap_or(Value::UNDEFINED),
            ),
            _ => AotCallOutcome::MotorErr(state.last_err.take().unwrap_or(VmError::TypeError)),
        }
    } else {
        let mut b = state.header.budget;
        let o =
            aot::exec_interpreted_fn(&mut ctx, mod_id, entry_fn, None, global_this, &[], &mut b);
        state.header.budget = b;
        o
    };

    let result = match entry_outcome {
        AotCallOutcome::Ok(val) => {
            if ctx.pending_jobs() > 0 {
                let mut b = state.header.budget;
                let poll_res = negu_vm::poll_jobs(&mut ctx, usize::MAX, b);
                b = ctx.last_budget_left;
                state.header.budget = b;
                poll_res.map_err(|e| format_vm_error(&e))?;
            }
            Ok(val)
        }
        AotCallOutcome::Thrown(exc) => {
            let (name, msg) = aot::describe_thrown(&ctx, exc);
            Err(format!("{name}: {msg}"))
        }
        AotCallOutcome::MotorErr(e) => Err(format_vm_error(&e)),
    };

    ctx.clear_aot_hooks();
    let value = result?;
    if !printed.get() && !value.is_undefined() {
        if let Some(n) = value.as_number() {
            println!("{}", format_number(n));
        } else {
            println!("{}", ctx.format_value(value));
        }
    }
    Ok(())
}

/// Punto de entrada invocado desde el símbolo `main` generado por `negu-aot`.
///
/// # Safety
/// Los punteros `argv`, `nbc_ptr` y `fn_table_ptr` deben ser válidos según sus
/// longitudes correspondientes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_main_entry(
    argc: i32,
    argv: *const *const c_char,
    nbc_ptr: *const u8,
    nbc_len: usize,
    fn_table_ptr: *const AotFnEntry,
    fn_count: usize,
) -> i32 {
    let res = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: punteros estáticos emitidos por el linker/sistema operativo.
        let mut args = Vec::new();
        if argc > 0 && !argv.is_null() {
            let raw_args = unsafe { slice::from_raw_parts(argv, argc as usize) };
            for &p in raw_args {
                if !p.is_null() {
                    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
                    args.push(s);
                }
            }
        }
        let nbc = if nbc_len > 0 && !nbc_ptr.is_null() {
            unsafe { slice::from_raw_parts(nbc_ptr, nbc_len) }
        } else {
            &[]
        };
        let fns = if fn_count > 0 && !fn_table_ptr.is_null() {
            unsafe { slice::from_raw_parts(fn_table_ptr, fn_count) }
        } else {
            &[]
        };
        run_main_inner(args, nbc, fns)
    }));
    match res {
        Ok(Ok(())) => 0,
        Ok(Err(msg)) => {
            eprintln!("error: {msg}");
            1
        }
        Err(_) => {
            eprintln!("error: pánico interno en runtime AOT");
            2
        }
    }
}

/// Enlaza un `AotFrame` en la pila nativa y comprueba el límite de recursión.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_frame_enter(
    state: *mut AotState,
    frame: *mut AotFrame,
    regs: *mut u64,
    len: u32,
    fn_idx: u32,
    closure_bits: u64,
    this_bits: u64,
) -> i32 {
    // SAFETY: `frame` y `regs` viven en el marco de pila del llamador durante toda
    // su ejecución y se desenlazan con `negu_aot_rt_frame_leave`.
    unsafe {
        if (*state).header.depth >= (*state).header.max_depth {
            let mod_id = (*state).mod_id;
            let cl = closure_bits;
            let th = this_bits;
            let mut b = (*state).header.budget;
            let cl_opt = Value::from_raw_bits_checked(cl).and_then(Value::as_object);
            let th_val = Value::from_raw_bits_checked(th).unwrap_or(Value::UNDEFINED);
            let o = aot::throw_new_error(
                ctx_mut(state),
                mod_id,
                fn_idx,
                0,
                cl_opt,
                th_val,
                JsErrorKind::RangeError,
                "Maximum call stack size exceeded",
                &mut b,
            );
            (*state).header.budget = b;
            return store_outcome(state, core::ptr::null_mut(), o);
        }
        if (*state).header.budget == 0 {
            (*state).last_err = Some(VmError::BudgetExceeded);
            return AOT_MOTOR_ERR;
        }
        if ((*state).header.budget & 1023) == 0 && ctx_mut(state).interrupt.is_interrupted() {
            (*state).last_err = Some(VmError::Interrupted);
            return AOT_MOTOR_ERR;
        }
        (*state).header.budget -= 1;
        let prev = (*state).header.top_frame.get();
        (*frame) = AotFrame {
            prev,
            regs,
            len,
            mod_id: (*state).mod_id,
            fn_idx,
            closure_bits,
            this_bits,
        };
        (*state).header.top_frame.set(frame);
        (*state).header.depth += 1;
        AOT_OK
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_frame_leave(state: *mut AotState, frame: *mut AotFrame) {
    // SAFETY: debe invocarse exactamente una vez emparejado con `frame_enter`.
    unsafe {
        (*state).header.top_frame.set((*frame).prev);
        (*state).header.depth = (*state).header.depth.saturating_sub(1);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_check_budget(state: *mut AotState, cost: u32) -> i32 {
    // SAFETY: `state` válido en el hilo actual.
    unsafe {
        let ctx = ctx_mut(state);
        if ctx.interrupt.is_interrupted() {
            (*state).last_err = Some(VmError::Interrupted);
            return AOT_MOTOR_ERR;
        }
        let c = cost as usize;
        if (*state).header.budget < c {
            (*state).header.budget = 0;
            (*state).last_err = Some(VmError::BudgetExceeded);
            return AOT_MOTOR_ERR;
        }
        (*state).header.budget -= c;
        AOT_OK
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_take_exc(state: *mut AotState) -> u64 {
    // SAFETY: `state` válido en el hilo actual.
    unsafe {
        let exc = (*state).last_thrown;
        (*state).last_thrown = Value::UNDEFINED.raw_bits();
        exc
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_throw_val(state: *mut AotState, exc_bits: u64) -> i32 {
    // SAFETY: `state` válido en el hilo actual.
    unsafe {
        (*state).last_thrown = exc_bits;
        AOT_THROWN
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_throw_tdz(state: *mut AotState, fn_idx: u32, pc: u32) -> i32 {
    // SAFETY: `state` válido en el hilo actual.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::throw_new_error(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            JsErrorKind::ReferenceError,
            "no se puede acceder a la variable antes de inicializarla",
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, core::ptr::null_mut(), o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_load_const(
    state: *mut AotState,
    const_idx: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let o = match aot::load_const(ctx_mut(state), mod_id, const_idx as usize) {
            Ok(v) => AotCallOutcome::Ok(v),
            Err(e) => AotCallOutcome::MotorErr(e),
        };
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_to_bool(state: *mut AotState, val_bits: u64) -> u32 {
    // SAFETY: `state` válido.
    unsafe { u32::from(aot::to_bool(ctx_mut(state), val(val_bits))) }
}

macro_rules! def_binop_rt {
    ($name:ident, $helper:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            state: *mut AotState,
            fn_idx: u32,
            pc: u32,
            lhs: u64,
            rhs: u64,
            out: *mut u64,
        ) -> i32 {
            // SAFETY: `state` y `out` válidos en el hilo actual.
            unsafe {
                let mod_id = (*state).mod_id;
                let cl = cur_closure(state);
                let th = cur_this(state);
                let mut b = (*state).header.budget;
                let o = aot::$helper(
                    ctx_mut(state),
                    mod_id,
                    fn_idx,
                    pc as usize,
                    cl,
                    th,
                    val(lhs),
                    val(rhs),
                    &mut b,
                );
                (*state).header.budget = b;
                store_outcome(state, out, o)
            }
        }
    };
}

def_binop_rt!(negu_aot_rt_add, add);

macro_rules! def_op_binop_rt {
    ($name:ident, $helper:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            state: *mut AotState,
            fn_idx: u32,
            pc: u32,
            opcode: u8,
            lhs: u64,
            rhs: u64,
            out: *mut u64,
        ) -> i32 {
            // SAFETY: `state` y `out` válidos en el hilo actual.
            unsafe {
                let mod_id = (*state).mod_id;
                let cl = cur_closure(state);
                let th = cur_this(state);
                let mut b = (*state).header.budget;
                let o = aot::$helper(
                    ctx_mut(state),
                    mod_id,
                    fn_idx,
                    pc as usize,
                    cl,
                    th,
                    opcode,
                    val(lhs),
                    val(rhs),
                    &mut b,
                );
                (*state).header.budget = b;
                store_outcome(state, out, o)
            }
        }
    };
}

def_op_binop_rt!(negu_aot_rt_num_binop, num_binop);
def_op_binop_rt!(negu_aot_rt_bitop, bitop);
def_op_binop_rt!(negu_aot_rt_cmp, cmp);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_eq(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    opcode: u8,
    lhs: u64,
    rhs: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let strict = matches!(opcode, op::STRICT_EQ | op::STRICT_NE);
        let negate = matches!(opcode, op::NE | op::STRICT_NE);
        let o = aot::eq(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(lhs),
            val(rhs),
            strict,
            negate,
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_unary(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    opcode: u8,
    operand: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::unary(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            opcode,
            val(operand),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_update(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    opcode: u8,
    operand: u64,
    old_out: *mut u64,
    acc_out: *mut u64,
) -> i32 {
    // SAFETY: `state`, `old_out` y `acc_out` son válidos en el hilo actual.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let (o, old_v) = aot::update(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            opcode,
            val(operand),
            &mut b,
        );
        (*state).header.budget = b;
        if !old_out.is_null() {
            *old_out = old_v.raw_bits();
        }
        store_outcome(state, acc_out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_in(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    key: u64,
    obj: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::op_in(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(key),
            val(obj),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_instanceof(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    lhs: u64,
    ctor: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::op_instanceof(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(lhs),
            val(ctor),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_load_global(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    atom_idx: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::load_global(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            atom_idx,
            &mut b,
        );
        (*state).header.budget = b;
        let st = store_outcome(state, out, o);
        if st == AOT_OK {
            populate_global_ic(state, atom_idx);
        }
        st
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_store_global(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    atom_idx: u32,
    val_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::store_global(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            atom_idx,
            val(val_bits),
            &mut b,
        );
        (*state).header.budget = b;
        let st = store_outcome(state, out, o);
        if st == AOT_OK {
            populate_global_ic(state, atom_idx);
        }
        st
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_decl_global(state: *mut AotState, atom_idx: u32) -> i32 {
    // SAFETY: `state` válido.
    unsafe {
        let mod_id = (*state).mod_id;
        let o = aot::decl_global(ctx_mut(state), mod_id, atom_idx);
        store_outcome(state, core::ptr::null_mut(), o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_typeof_global(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    atom_idx: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::typeof_global(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            atom_idx,
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_get_prop(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    obj_bits: u64,
    atom_idx: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::get_prop(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(obj_bits),
            atom_idx,
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_set_prop(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    obj_bits: u64,
    atom_idx: u32,
    val_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::set_prop(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(obj_bits),
            atom_idx,
            val(val_bits),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_get_elem(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    obj_bits: u64,
    key_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::get_elem(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(obj_bits),
            val(key_bits),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_set_elem(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    obj_bits: u64,
    key_bits: u64,
    val_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let mut b = (*state).header.budget;
        let o = aot::set_elem(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            val(obj_bits),
            val(key_bits),
            val(val_bits),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_new_obj(state: *mut AotState, out: *mut u64) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe { store_outcome(state, out, aot::new_obj(ctx_mut(state))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_new_array(state: *mut AotState, out: *mut u64) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe { store_outcome(state, out, aot::new_array(ctx_mut(state))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_array_push(
    state: *mut AotState,
    arr_bits: u64,
    elem_bits: u64,
) -> i32 {
    // SAFETY: `state` válido.
    unsafe {
        store_outcome(
            state,
            core::ptr::null_mut(),
            aot::array_push(ctx_mut(state), val(arr_bits), val(elem_bits)),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_make_cell(
    state: *mut AotState,
    init_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe { store_outcome(state, out, aot::make_cell(ctx_mut(state), val(init_bits))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_load_cell(
    state: *mut AotState,
    cell_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe { store_outcome(state, out, aot::load_cell(ctx_mut(state), val(cell_bits))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_store_cell(
    state: *mut AotState,
    cell_bits: u64,
    val_bits: u64,
) -> i32 {
    // SAFETY: `state` válido.
    unsafe {
        store_outcome(
            state,
            core::ptr::null_mut(),
            aot::store_cell(ctx_mut(state), val(cell_bits), val(val_bits)),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_load_upval(
    state: *mut AotState,
    uv_idx: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state` y `out` válidos.
    unsafe {
        let cl = cur_closure(state);
        store_outcome(state, out, aot::load_upval(ctx_mut(state), cl, uv_idx))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_store_upval(
    state: *mut AotState,
    uv_idx: u32,
    val_bits: u64,
) -> i32 {
    // SAFETY: `state` válido.
    unsafe {
        let cl = cur_closure(state);
        store_outcome(
            state,
            core::ptr::null_mut(),
            aot::store_upval(ctx_mut(state), cl, uv_idx, val(val_bits)),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_make_closure(
    state: *mut AotState,
    child_fn: u32,
    regs_ptr: *const u64,
    regs_len: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state`, `regs_ptr` (para `regs_len`) y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let regs = if regs_len > 0 && !regs_ptr.is_null() {
            slice::from_raw_parts(regs_ptr, regs_len as usize)
        } else {
            &[]
        };
        let o = aot::make_closure(ctx_mut(state), mod_id, child_fn, cl, regs);
        store_outcome(state, out, o)
    }
}

/// Despacho de llamadas JS con ruta rápida directa nativo → nativo para
/// funciones bytecode compiladas en el mismo módulo (`fibonacci`, `closures`, etc.).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_call(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    callee_bits: u64,
    this_bits: u64,
    args_ptr: *const u64,
    argc: u32,
    is_construct: u32,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state`, `args_ptr` (para `argc`) y `out` válidos.
    unsafe {
        let callee_val = val(callee_bits);
        let call_this = if this_bits == u64::MAX {
            Value::UNDEFINED
        } else {
            val(this_bits)
        };
        // Ruta rápida directa nativo -> nativo sin construir `Runner` ni `Vec`.
        if is_construct == 0
            && let Some(oh) = callee_val.as_object()
            && let Ok(obj) = ctx_mut(state).heap.get_object(oh)
            && let ObjectKind::Function(fd) = &obj.kind
            && let FunctionTarget::Bytecode {
                module_id,
                fn_idx: target_fn,
            } = fd.target
            && module_id == (*state).mod_id
            && let Some(native_fn) = (*state)
                .fn_table
                .as_slice()
                .get(target_fn as usize)
                .and_then(|o| *o)
        {
            let target_flags = ctx_mut(state)
                .modules
                .get(module_id as usize)
                .and_then(|m| m.module.functions().get(target_fn as usize))
                .map(|f| f.flags)
                .unwrap_or(0);
            let effective_this = if (target_flags & (fn_flags::STRICT | fn_flags::ARROW)) != 0 {
                call_this
            } else if call_this.is_null() || call_this.is_undefined() {
                Value::from_object(ctx_mut(state).intrinsics.global_obj)
            } else {
                call_this
            };
            return native_fn(
                state,
                callee_bits,
                effective_this.raw_bits(),
                args_ptr,
                argc,
                out,
            );
        }
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let args: Vec<Value> = if argc > 0 && !args_ptr.is_null() {
            slice::from_raw_parts(args_ptr, argc as usize)
                .iter()
                .map(|&b| val(b))
                .collect()
        } else {
            Vec::new()
        };
        let mut b = (*state).header.budget;
        let o = aot::call_value(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            callee_val,
            call_this,
            &args,
            is_construct != 0,
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}

/// Fallback genérico para opcodes fríos (`DEF_METHOD`, `ARRAY_SPREAD`,
/// `OBJ_SPREAD`, `DEL_PROP`, `DEL_ELEM`, `NEW_REGEXP`, `CALL_SPREAD`,
/// `CONSTRUCT_SPREAD`, `SET_PROTO`, etc.) ejecutando la semántica exacta de
/// `Runner::dispatch_cold`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn negu_aot_rt_exec_cold(
    state: *mut AotState,
    fn_idx: u32,
    pc: u32,
    regs_ptr: *mut u64,
    regs_len: u32,
    acc_bits: u64,
    out: *mut u64,
) -> i32 {
    // SAFETY: `state`, `regs_ptr` (para `regs_len`) y `out` válidos.
    unsafe {
        let mod_id = (*state).mod_id;
        let cl = cur_closure(state);
        let th = cur_this(state);
        let regs = if regs_len > 0 && !regs_ptr.is_null() {
            slice::from_raw_parts_mut(regs_ptr, regs_len as usize)
        } else {
            &mut []
        };
        let mut b = (*state).header.budget;
        let o = aot::exec_cold_at_pc(
            ctx_mut(state),
            mod_id,
            fn_idx,
            pc as usize,
            cl,
            th,
            regs,
            val(acc_bits),
            &mut b,
        );
        (*state).header.budget = b;
        store_outcome(state, out, o)
    }
}
