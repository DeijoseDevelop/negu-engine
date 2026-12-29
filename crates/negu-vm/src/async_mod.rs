//! `Promise`, `Generator`/`async`/`await`, iteradores `[Symbol.iterator]`,
//! módulos ES con live bindings (`UpvalueCell`) y despacho opcional de `Intl`
//! (`ADR-0023`). `#![no_std]` + `alloc`, cero `unsafe`.

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use negu_builtins::layer2::sym;
use negu_builtins::native;
use negu_gc::{
    FunctionTarget, GeneratorData, GeneratorState, NativeFnId, ObjectKind, PromiseReaction,
    PromiseState,
};
use negu_runtime::{AtomId, JsErrorKind, ObjectHandle, PropertyAttrs, Value};

use crate::frame::{CallFrame, IterState};
use crate::{Job, Runner, VmContext, VmError, ops};

macro_rules! roots {
    ($s:expr) => {
        crate::frame::VmRoots {
            intrinsics: &$s.ctx.intrinsics,
            extra: &$s.ctx.roots,
            jobs: &$s.ctx.jobs,
            modules: &$s.ctx.modules,
            module_generations: &$s.ctx.module_generations,
            modern: $s.ctx.modern.as_deref(),
            #[cfg(feature = "aot-hooks")]
            aot_roots: $s.ctx.aot_root_tracer.as_deref(),
            regs: &$s.regs,
            frames: &$s.frames,
            acc: $s.acc,
            temp: $s.temp,
            last_thrown: $s.last_thrown,
            active_joins: &$s.active_joins,
            iter_stack: &$s.iter_stack,
        }
    };
}

macro_rules! snap {
    ($s:expr) => {
        RunnerSnapshot {
            regs: &$s.regs,
            frames: &$s.frames,
            acc: $s.acc,
            temp: $s.temp,
            last_thrown: $s.last_thrown,
            active_joins: &$s.active_joins,
            iter_stack: &$s.iter_stack,
        }
    };
}

enum ResumeOutcome {
    Stepped(Value, bool),
    AlreadyRunning,
}

#[derive(Clone, Copy)]
pub(crate) struct RunnerSnapshot<'a> {
    regs: &'a [Value],
    frames: &'a [CallFrame],
    acc: Value,
    temp: Value,
    last_thrown: Option<Value>,
    active_joins: &'a [ObjectHandle],
    iter_stack: &'a [IterState],
}

struct CombinedRoots<'a> {
    intrinsics: &'a negu_builtins::Intrinsics,
    extra: &'a negu_gc::RootStack,
    jobs: &'a alloc::collections::VecDeque<Job>,
    modules: &'a [crate::context::LoadedModule],
    module_generations: &'a [u32],
    modern: Option<&'a crate::context::ModernContextState>,
    #[cfg(feature = "aot-hooks")]
    aot_roots: Option<&'a dyn crate::aot::AotRootTracer>,
    runner: Option<RunnerSnapshot<'a>>,
}

impl negu_gc::TraceRoots for CombinedRoots<'_> {
    fn trace(&self, tracer: &mut negu_gc::Tracer<'_>) {
        if let Some(r) = self.runner {
            crate::frame::VmRoots {
                intrinsics: self.intrinsics,
                extra: self.extra,
                jobs: self.jobs,
                modules: self.modules,
                module_generations: self.module_generations,
                modern: self.modern,
                #[cfg(feature = "aot-hooks")]
                aot_roots: self.aot_roots,
                regs: r.regs,
                frames: r.frames,
                acc: r.acc,
                temp: r.temp,
                last_thrown: r.last_thrown,
                active_joins: r.active_joins,
                iter_stack: r.iter_stack,
            }
            .trace(tracer);
        } else {
            crate::frame::ContextRoots {
                intrinsics: self.intrinsics,
                extra: self.extra,
                jobs: self.jobs,
                modules: self.modules,
                module_generations: self.module_generations,
                modern: self.modern,
                #[cfg(feature = "aot-hooks")]
                aot_roots: self.aot_roots,
            }
            .trace(tracer);
        }
    }
}

fn aggregate_rejection(
    ctx: &mut VmContext,
    errors: ObjectHandle,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<ObjectHandle, VmError> {
    macro_rules! current {
        () => {
            CombinedRoots {
                intrinsics: &ctx.intrinsics,
                extra: &ctx.roots,
                jobs: &ctx.jobs,
                modules: &ctx.modules,
                module_generations: &ctx.module_generations,
                modern: ctx.modern.as_deref(),
                #[cfg(feature = "aot-hooks")]
                aot_roots: ctx.aot_root_tracer.as_deref(),
                runner: runner.copied(),
            }
        };
    }
    let scope = ctx.roots.open_scope();
    ctx.roots.push(Value::from_object(errors));
    let res = (|| {
        let msg = ctx
            .heap
            .alloc_str("All promises were rejected", &current!())?;
        ctx.roots.push(Value::from_string(msg));
        let obj = ctx.heap.alloc_error(
            Some(ctx.intrinsics.modern()?.aggregate_error_proto),
            JsErrorKind::Error,
            msg,
            &current!(),
        )?;
        ctx.roots.push(Value::from_object(obj));
        for (name, value) in [
            ("errors", Value::from_object(errors)),
            ("message", Value::from_string(msg)),
        ] {
            ctx.heap.set_property_attrs(
                obj,
                ctx.atoms.intern_str(name),
                value,
                PropertyAttrs::NON_ENUM,
                &current!(),
            )?;
        }
        Ok(obj)
    })();
    ctx.roots.close_scope(scope);
    res
}
fn push_internal_fn(
    ctx: &mut VmContext,
    name: &str,
    arity: u8,
    native_id: NativeFnId,
    upvalues: Vec<Value>,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<Value, VmError> {
    let scope = ctx.roots.open_scope();
    for &u in &upvalues {
        ctx.roots.push(u);
    }
    let res = (|| {
        let atom = ctx.atoms.intern_str(name);
        let roots = CombinedRoots {
            intrinsics: &ctx.intrinsics,
            extra: &ctx.roots,
            jobs: &ctx.jobs,
            modules: &ctx.modules,
            module_generations: &ctx.module_generations,
            modern: ctx.modern.as_deref(),
            #[cfg(feature = "aot-hooks")]
            aot_roots: ctx.aot_root_tracer.as_deref(),
            runner: runner.copied(),
        };
        let f = ctx.heap.alloc_function(
            Some(ctx.intrinsics.function_proto),
            atom,
            arity,
            FunctionTarget::Native(native_id),
            upvalues,
            &roots,
        )?;
        Ok(Value::from_object(f))
    })();
    ctx.roots.close_scope(scope);
    res
}

fn make_iter_result(
    ctx: &mut VmContext,
    value: Value,
    done: bool,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<Value, VmError> {
    let scope = ctx.roots.open_scope();
    ctx.roots.push(value);
    let res = (|| {
        let obj = {
            let roots = CombinedRoots {
                intrinsics: &ctx.intrinsics,
                extra: &ctx.roots,
                jobs: &ctx.jobs,
                modules: &ctx.modules,
                module_generations: &ctx.module_generations,
                modern: ctx.modern.as_deref(),
                #[cfg(feature = "aot-hooks")]
                aot_roots: ctx.aot_root_tracer.as_deref(),
                runner: runner.copied(),
            };
            ctx.heap
                .alloc_ordinary(Some(ctx.intrinsics.object_proto), &roots)?
        };
        ctx.roots.push(Value::from_object(obj));
        let a_val = ctx.atoms.intern_str("value");
        let a_done = ctx.atoms.intern_str("done");
        let roots = CombinedRoots {
            intrinsics: &ctx.intrinsics,
            extra: &ctx.roots,
            jobs: &ctx.jobs,
            modules: &ctx.modules,
            module_generations: &ctx.module_generations,
            modern: ctx.modern.as_deref(),
            #[cfg(feature = "aot-hooks")]
            aot_roots: ctx.aot_root_tracer.as_deref(),
            runner: runner.copied(),
        };
        ctx.heap.set_property(obj, a_val, value, &roots)?;
        ctx.heap
            .set_property(obj, a_done, Value::from_bool(done), &roots)?;
        Ok(Value::from_object(obj))
    })();
    ctx.roots.close_scope(scope);
    res
}

fn enqueue_reaction_job(
    ctx: &mut VmContext,
    reaction: PromiseReaction,
    settled_state: PromiseState,
    settled_val: Value,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<(), VmError> {
    let handler = match settled_state {
        PromiseState::Fulfilled => reaction.on_fulfilled,
        PromiseState::Rejected => reaction.on_rejected,
        PromiseState::Pending => None,
    };
    let child = reaction.child;
    let is_rejected = settled_state == PromiseState::Rejected;
    let upvalues = vec![
        Value::from_object(child),
        settled_val,
        handler.unwrap_or(Value::UNDEFINED),
        Value::from_bool(is_rejected),
    ];
    let job_fn = push_internal_fn(
        ctx,
        "promiseJob",
        0,
        native::PROMISE_REACTION_JOB,
        upvalues,
        runner,
    )?;
    if ctx.jobs.len() >= ctx.max_jobs {
        return Err(VmError::JobQueueFull);
    }
    ctx.jobs.push_back(Job {
        callee: job_fn,
        this_val: Value::UNDEFINED,
        args: Vec::new(),
    });
    Ok(())
}

pub(crate) fn settle_promise_in_ctx(
    ctx: &mut VmContext,
    promise: ObjectHandle,
    target_state: PromiseState,
    val: Value,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<(), VmError> {
    let reactions = {
        let ObjectKind::Promise(pd) = &mut ctx.heap.get_object_mut(promise)?.kind else {
            return Ok(());
        };
        if pd.state != PromiseState::Pending {
            return Ok(());
        }
        pd.state = target_state;
        pd.result = val;
        core::mem::take(&mut pd.reactions)
    };
    let scope = ctx.roots.open_scope();
    ctx.roots.push(val);
    for r in &reactions {
        ctx.roots.push(Value::from_object(r.child));
        if let Some(f) = r.on_fulfilled {
            ctx.roots.push(f);
        }
        if let Some(rj) = r.on_rejected {
            ctx.roots.push(rj);
        }
    }
    let res = (|| {
        for r in reactions {
            enqueue_reaction_job(ctx, r, target_state, val, runner)?;
        }
        Ok(())
    })();
    ctx.roots.close_scope(scope);
    res
}

pub(crate) fn resolve_promise_in_ctx(
    ctx: &mut VmContext,
    promise: ObjectHandle,
    val: Value,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<(), VmError> {
    if let Some(oh) = val.as_object()
        && oh != promise
        && let Ok(ObjectKind::Promise(pd)) = ctx.heap.get_object_mut(oh).map(|o| &mut o.kind)
    {
        let st = pd.state;
        let res = pd.result;
        if st == PromiseState::Pending {
            pd.reactions.push(PromiseReaction {
                on_fulfilled: None,
                on_rejected: None,
                child: promise,
            });
            return Ok(());
        }
        return settle_promise_in_ctx(ctx, promise, st, res, runner);
    }
    settle_promise_in_ctx(ctx, promise, PromiseState::Fulfilled, val, runner)
}

fn attach_then_in_ctx(
    ctx: &mut VmContext,
    promise: ObjectHandle,
    on_fulfilled: Option<Value>,
    on_rejected: Option<Value>,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<ObjectHandle, VmError> {
    let scope = ctx.roots.open_scope();
    ctx.roots.push(Value::from_object(promise));
    if let Some(f) = on_fulfilled {
        ctx.roots.push(f);
    }
    if let Some(r) = on_rejected {
        ctx.roots.push(r);
    }
    let res = (|| {
        let child = {
            let roots = CombinedRoots {
                intrinsics: &ctx.intrinsics,
                extra: &ctx.roots,
                jobs: &ctx.jobs,
                modules: &ctx.modules,
                module_generations: &ctx.module_generations,
                modern: ctx.modern.as_deref(),
                #[cfg(feature = "aot-hooks")]
                aot_roots: ctx.aot_root_tracer.as_deref(),
                runner: runner.copied(),
            };
            ctx.heap
                .alloc_promise(Some(ctx.intrinsics.modern()?.promise_proto), &roots)?
        };
        ctx.roots.push(Value::from_object(child));
        let reaction = PromiseReaction {
            on_fulfilled,
            on_rejected,
            child,
        };
        let settled = {
            let ObjectKind::Promise(pd) = &mut ctx.heap.get_object_mut(promise)?.kind else {
                return Err(VmError::TypeError);
            };
            if pd.state == PromiseState::Pending {
                pd.reactions.push(reaction);
                None
            } else {
                Some((pd.state, pd.result))
            }
        };
        if let Some((st, val)) = settled {
            enqueue_reaction_job(ctx, reaction, st, val, runner)?;
        }
        Ok(child)
    })();
    ctx.roots.close_scope(scope);
    res
}

pub(crate) fn is_callable(ctx: &VmContext, v: Value) -> bool {
    v.as_object()
        .and_then(|o| ctx.heap.get_object(o).ok())
        .is_some_and(|o| {
            matches!(
                o.kind,
                ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
            )
        })
}

fn make_resolve_reject(
    ctx: &mut VmContext,
    promise: ObjectHandle,
    runner: Option<&RunnerSnapshot<'_>>,
) -> Result<(Value, Value), VmError> {
    let scope = ctx.roots.open_scope();
    ctx.roots.push(Value::from_object(promise));
    let res = (|| {
        let already = {
            let roots = CombinedRoots {
                intrinsics: &ctx.intrinsics,
                extra: &ctx.roots,
                jobs: &ctx.jobs,
                modules: &ctx.modules,
                module_generations: &ctx.module_generations,
                modern: ctx.modern.as_deref(),
                #[cfg(feature = "aot-hooks")]
                aot_roots: ctx.aot_root_tracer.as_deref(),
                runner: runner.copied(),
            };
            ctx.heap.alloc_upvalue(Value::FALSE, &roots)?
        };
        ctx.roots.push(Value::from_object(already));
        let resolve_fn = push_internal_fn(
            ctx,
            "resolve",
            1,
            native::PROMISE_RESOLVE_FN,
            vec![Value::from_object(promise), Value::from_object(already)],
            runner,
        )?;
        ctx.roots.push(resolve_fn);
        let reject_fn = push_internal_fn(
            ctx,
            "reject",
            1,
            native::PROMISE_REJECT_FN,
            vec![Value::from_object(promise), Value::from_object(already)],
            runner,
        )?;
        Ok((resolve_fn, reject_fn))
    })();
    ctx.roots.close_scope(scope);
    res
}

fn snapshot_iters(iters: &[IterState]) -> Vec<(u8, Vec<Value>, usize)> {
    iters
        .iter()
        .map(|it| match it {
            IterState::Keys { keys, idx } => (0, keys.clone(), *idx),
            IterState::Values { items, idx } => (1, items.clone(), *idx),
            IterState::Array { obj, idx } => (2, vec![Value::from_object(*obj)], *idx),
            IterState::String { str_h, idx } => (3, vec![Value::from_string(*str_h)], *idx),
            IterState::Custom {
                iter_obj,
                next_fn,
                done,
            } => (
                4,
                vec![Value::from_object(*iter_obj), *next_fn],
                usize::from(*done),
            ),
        })
        .collect()
}

fn restore_iters(snaps: &[(u8, Vec<Value>, usize)]) -> Vec<IterState> {
    snaps
        .iter()
        .filter_map(|(tag, vals, idx)| match *tag {
            0 => Some(IterState::Keys {
                keys: vals.clone(),
                idx: *idx,
            }),
            1 => Some(IterState::Values {
                items: vals.clone(),
                idx: *idx,
            }),
            2 => vals
                .first()
                .and_then(|v| v.as_object())
                .map(|obj| IterState::Array { obj, idx: *idx }),
            3 => vals
                .first()
                .and_then(|v| v.as_string())
                .map(|str_h| IterState::String { str_h, idx: *idx }),
            4 => {
                let iter_obj = vals.first().and_then(|v| v.as_object())?;
                let next_fn = vals.get(1).copied()?;
                Some(IterState::Custom {
                    iter_obj,
                    next_fn,
                    done: *idx != 0,
                })
            }
            _ => None,
        })
        .collect()
}

impl<const NANO: bool> Runner<'_, NANO> {
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_generator_or_async(
        &mut self,
        fn_obj: ObjectHandle,
        module_id: u32,
        fn_idx: u32,
        this_val: Value,
        args: &[Value],
        is_async: bool,
        is_gen: bool,
    ) -> Result<Value, VmError> {
        let (frame_size, arity) = {
            let fd = &self.ctx.modules[module_id as usize].module.functions()[fn_idx as usize];
            (fd.frame_size as usize, fd.arity as usize)
        };
        let mut regs = vec![Value::UNDEFINED; frame_size];
        for (i, slot) in regs.iter_mut().enumerate().take(arity.min(frame_size)) {
            if let Some(&a) = args.get(i) {
                *slot = a;
            }
        }
        let is_async_gen = is_async && is_gen;
        let async_promise = if is_async && !is_gen {
            Some(self.ctx.heap.alloc_promise(
                Some(self.ctx.intrinsics.modern()?.promise_proto),
                &roots!(self),
            )?)
        } else {
            None
        };
        let gen_data = GeneratorData {
            state: GeneratorState::SuspendedStart,
            module_id,
            fn_idx,
            pc: 0,
            closure: Some(fn_obj),
            this_val,
            regs,
            args: Some(args.to_vec()),
            saved_iters: Vec::new(),
            async_promise,
            is_async_gen,
            last_suspend_was_await: false,
        };
        let gen_h = self.ctx.heap.alloc_generator(
            Some(self.ctx.intrinsics.modern()?.generator_proto),
            gen_data,
            &roots!(self),
        )?;
        if let Some(promise_h) = async_promise {
            self.drive_async(gen_h, Value::UNDEFINED, false)?;
            Ok(Value::from_object(promise_h))
        } else {
            Ok(Value::from_object(gen_h))
        }
    }

    #[inline(never)]
    fn drive_async_gen(
        &mut self,
        gen_h: ObjectHandle,
        promise_h: ObjectHandle,
        sent: Value,
        is_throw: bool,
    ) -> Result<(), VmError> {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(gen_h));
        self.ctx.roots.push(Value::from_object(promise_h));
        let res = (|| {
            let step_res = self.resume_generator_raw(gen_h, sent, is_throw);
            let was_await = match &self.ctx.heap.get_object(gen_h)?.kind {
                ObjectKind::Generator(g) => g.last_suspend_was_await,
                _ => false,
            };
            match step_res {
                Ok(ResumeOutcome::AlreadyRunning) => {
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        JsErrorKind::TypeError,
                        "Generator is already running",
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise_h,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Ok(ResumeOutcome::Stepped(val, true)) => {
                    self.ctx.roots.push(val);
                    let s = snap!(self);
                    let iter_res = make_iter_result(self.ctx, val, true, Some(&s))?;
                    self.ctx.roots.push(iter_res);
                    let s = snap!(self);
                    resolve_promise_in_ctx(self.ctx, promise_h, iter_res, Some(&s))?;
                }
                Ok(ResumeOutcome::Stepped(val, false)) if !was_await => {
                    self.ctx.roots.push(val);
                    let s = snap!(self);
                    let iter_res = make_iter_result(self.ctx, val, false, Some(&s))?;
                    self.ctx.roots.push(iter_res);
                    let s = snap!(self);
                    resolve_promise_in_ctx(self.ctx, promise_h, iter_res, Some(&s))?;
                }
                Ok(ResumeOutcome::Stepped(awaited, false)) => {
                    self.ctx.roots.push(awaited);
                    let p_obj = self
                        .promise_resolve_static(awaited)?
                        .as_object()
                        .ok_or(VmError::TypeError)?;
                    self.ctx.roots.push(Value::from_object(p_obj));
                    let s = snap!(self);
                    let ok_cb = push_internal_fn(
                        self.ctx,
                        "asyncGenResumeOk",
                        1,
                        native::ASYNC_GEN_RESUME_OK,
                        vec![Value::from_object(gen_h), Value::from_object(promise_h)],
                        Some(&s),
                    )?;
                    self.ctx.roots.push(ok_cb);
                    let s = snap!(self);
                    let err_cb = push_internal_fn(
                        self.ctx,
                        "asyncGenResumeErr",
                        1,
                        native::ASYNC_GEN_RESUME_ERR,
                        vec![Value::from_object(gen_h), Value::from_object(promise_h)],
                        Some(&s),
                    )?;
                    self.ctx.roots.push(err_cb);
                    let s = snap!(self);
                    let _ =
                        attach_then_in_ctx(self.ctx, p_obj, Some(ok_cb), Some(err_cb), Some(&s))?;
                }
                Err(VmError::UncaughtException { name, message, .. }) => {
                    let kind = match name.as_str() {
                        "TypeError" => JsErrorKind::TypeError,
                        "RangeError" => JsErrorKind::RangeError,
                        "SyntaxError" => JsErrorKind::SyntaxError,
                        "ReferenceError" => JsErrorKind::ReferenceError,
                        "EvalError" => JsErrorKind::EvalError,
                        "URIError" => JsErrorKind::URIError,
                        _ => JsErrorKind::Error,
                    };
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        kind,
                        &message,
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise_h,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Err(VmError::StackOverflow) => {
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise_h,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Err(e) => return Err(e),
            }
            Ok(())
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[inline(never)]
    pub(crate) fn drive_async(
        &mut self,
        gen_h: ObjectHandle,
        sent: Value,
        is_throw: bool,
    ) -> Result<(), VmError> {
        let promise_h = match &self.ctx.heap.get_object(gen_h)?.kind {
            ObjectKind::Generator(g) => g.async_promise,
            _ => None,
        };
        let Some(promise_h) = promise_h else {
            return Ok(());
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(gen_h));
        self.ctx.roots.push(Value::from_object(promise_h));
        let res = (|| {
            let step_res = self.resume_generator_raw(gen_h, sent, is_throw);
            match step_res {
                Ok(ResumeOutcome::AlreadyRunning) => {
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        JsErrorKind::TypeError,
                        "Generator is already running",
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise_h,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Ok(ResumeOutcome::Stepped(val, true)) => {
                    let s = snap!(self);
                    resolve_promise_in_ctx(self.ctx, promise_h, val, Some(&s))?;
                }
                Ok(ResumeOutcome::Stepped(awaited, false)) => {
                    self.ctx.roots.push(awaited);
                    let p_obj = self
                        .promise_resolve_static(awaited)?
                        .as_object()
                        .ok_or(VmError::TypeError)?;
                    self.ctx.roots.push(Value::from_object(p_obj));
                    let s = snap!(self);
                    let ok_cb = push_internal_fn(
                        self.ctx,
                        "asyncResumeOk",
                        1,
                        native::ASYNC_RESUME_OK,
                        vec![Value::from_object(gen_h)],
                        Some(&s),
                    )?;
                    self.ctx.roots.push(ok_cb);
                    let s = snap!(self);
                    let err_cb = push_internal_fn(
                        self.ctx,
                        "asyncResumeErr",
                        1,
                        native::ASYNC_RESUME_ERR,
                        vec![Value::from_object(gen_h)],
                        Some(&s),
                    )?;
                    self.ctx.roots.push(err_cb);
                    let s = snap!(self);
                    let _ =
                        attach_then_in_ctx(self.ctx, p_obj, Some(ok_cb), Some(err_cb), Some(&s))?;
                }
                Err(VmError::UncaughtException { name, message, .. }) => {
                    let kind = match name.as_str() {
                        "TypeError" => JsErrorKind::TypeError,
                        "RangeError" => JsErrorKind::RangeError,
                        "SyntaxError" => JsErrorKind::SyntaxError,
                        "ReferenceError" => JsErrorKind::ReferenceError,
                        "EvalError" => JsErrorKind::EvalError,
                        "URIError" => JsErrorKind::URIError,
                        _ => JsErrorKind::Error,
                    };
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        kind,
                        &message,
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise_h,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Err(VmError::StackOverflow) => {
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise_h,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Err(e) => return Err(e),
            }
            Ok(())
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[inline(never)]
    fn resume_generator_raw(
        &mut self,
        gen_h: ObjectHandle,
        sent: Value,
        is_throw: bool,
    ) -> Result<ResumeOutcome, VmError> {
        let (state, module_id, fn_idx, pc, closure, this_val) =
            match &self.ctx.heap.get_object(gen_h)?.kind {
                ObjectKind::Generator(gd) => (
                    gd.state,
                    gd.module_id,
                    gd.fn_idx,
                    gd.pc,
                    gd.closure,
                    gd.this_val,
                ),
                _ => return Err(VmError::TypeError),
            };
        match state {
            GeneratorState::Completed => {
                return Ok(ResumeOutcome::Stepped(Value::UNDEFINED, true));
            }
            GeneratorState::Executing => {
                // ECMA-262 §27.5.3.3: reanudar un generador en ejecución lanza TypeError.
                return Ok(ResumeOutcome::AlreadyRunning);
            }
            GeneratorState::SuspendedStart | GeneratorState::SuspendedYield => {}
        }
        if self.ctx.active_call_depth + self.frames.len() >= self.ctx.max_call_depth
            || self.ctx.active_native_depth >= self.ctx.max_native_depth
        {
            return Err(VmError::StackOverflow);
        }
        let was_yield = state == GeneratorState::SuspendedYield;
        let (gen_regs, gen_saved_iters, gen_args) =
            match &mut self.ctx.heap.get_object_mut(gen_h)?.kind {
                ObjectKind::Generator(gd) => {
                    gd.state = GeneratorState::Executing;
                    (
                        core::mem::take(&mut gd.regs),
                        core::mem::take(&mut gd.saved_iters),
                        gd.args.take(),
                    )
                }
                _ => return Err(VmError::TypeError),
            };
        let saved_regs = core::mem::take(&mut self.regs);
        let saved_iters = core::mem::take(&mut self.iter_stack);
        let saved_acc = self.acc;
        let caller_scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(gen_h));
        self.ctx.roots.push(sent);
        self.ctx.roots.push(saved_acc);
        for &v in &saved_regs {
            self.ctx.roots.push(v);
        }
        for it in &saved_iters {
            match it {
                IterState::Keys { keys, .. } => {
                    for &k in keys {
                        self.ctx.roots.push(k);
                    }
                }
                IterState::Values { items, .. } => {
                    for &v in items {
                        self.ctx.roots.push(v);
                    }
                }
                IterState::Array { obj, .. } => self.ctx.roots.push(Value::from_object(*obj)),
                IterState::String { str_h, .. } => self.ctx.roots.push(Value::from_string(*str_h)),
                IterState::Custom {
                    iter_obj, next_fn, ..
                } => {
                    self.ctx.roots.push(Value::from_object(*iter_obj));
                    self.ctx.roots.push(*next_fn);
                }
            }
        }
        let stop_depth = self.frames.len();
        let frame_size = gen_regs.len();
        self.regs = gen_regs;
        self.iter_stack = restore_iters(&gen_saved_iters);
        self.acc = if was_yield { sent } else { Value::UNDEFINED };
        self.frames.push(CallFrame {
            module_id,
            fn_idx,
            pc,
            reg_base: 0,
            frame_size,
            closure,
            this_val,
            construct_obj: None,
            new_target: Value::UNDEFINED,
            is_derived_ctor: false,
            super_pending: false,
            generator_obj: Some(gen_h),
            pending: None,
            args: gen_args,
        });
        let prev_native_depth = self.ctx.active_native_depth;
        self.ctx.active_native_depth = prev_native_depth + 1;
        let run_res = if is_throw && was_yield {
            match self.unwind(sent, stop_depth) {
                Ok(true) => self.run_until_depth(stop_depth),
                Ok(false) => Err(VmError::TypeError),
                Err(e) => Err(e),
            }
        } else {
            self.run_until_depth(stop_depth)
        };
        self.ctx.active_native_depth = prev_native_depth;
        let done = match &self.ctx.heap.get_object(gen_h)?.kind {
            ObjectKind::Generator(gd) => gd.state != GeneratorState::SuspendedYield,
            _ => true,
        };
        if done && let ObjectKind::Generator(gd) = &mut self.ctx.heap.get_object_mut(gen_h)?.kind {
            gd.state = GeneratorState::Completed;
            gd.regs.clear();
            gd.saved_iters.clear();
        }
        self.frames.truncate(stop_depth);
        self.regs = saved_regs;
        self.iter_stack = saved_iters;
        self.acc = saved_acc;
        self.ctx.roots.close_scope(caller_scope);
        run_res.map(|v| ResumeOutcome::Stepped(v, done))
    }

    #[inline(never)]
    pub(crate) fn suspend_current_generator(
        &mut self,
        top: usize,
        pc: usize,
        yielded: Value,
        is_await: bool,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let Some(gen_h) = self.frames[top].generator_obj else {
            return Err(VmError::TypeError);
        };
        let popped = self.frames.pop().ok_or(VmError::InvalidBytecode)?;
        let regs_slice = self.regs.split_off(popped.reg_base);
        let iter_snaps = snapshot_iters(&self.iter_stack);
        self.iter_stack.clear();
        if let ObjectKind::Generator(gd) = &mut self.ctx.heap.get_object_mut(gen_h)?.kind {
            gd.state = GeneratorState::SuspendedYield;
            gd.pc = pc;
            gd.regs = regs_slice;
            gd.args = popped.args;
            gd.saved_iters = iter_snaps;
            gd.last_suspend_was_await = is_await;
        }
        self.acc = yielded;
        Ok(self.frames.len() == stop_depth)
    }

    pub(crate) fn try_custom_iter(&mut self, val: Value) -> Result<Option<IterState>, VmError> {
        if val.is_null() || val.is_undefined() {
            return Ok(None);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(val);
        let res = (|| -> Result<Option<IterState>, VmError> {
            let a_iter = self.ctx.atoms.intern_symbol(sym::ITERATOR);
            let iter_method = if val.is_object() {
                self.read_prop_value(val, a_iter, self.frames.len())?
            } else if val.is_string() {
                self.read_prop_value(
                    Value::from_object(self.ctx.intrinsics.string_proto),
                    a_iter,
                    self.frames.len(),
                )?
            } else {
                return Ok(None);
            };
            if iter_method.is_undefined() || iter_method.is_null() {
                return Ok(None);
            }
            self.ctx.roots.push(iter_method);
            if !is_callable(self.ctx, iter_method) {
                return Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("Symbol.iterator is not a function"),
                    stack: String::new(),
                });
            }
            let iter_v = self.invoke_callback(iter_method, val, &[])?;
            self.ctx.roots.push(iter_v);
            let Some(iter_obj) = iter_v.as_object() else {
                return Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("Result of the Symbol.iterator method is not an object"),
                    stack: String::new(),
                });
            };
            let a_next = self.ctx.atoms.intern_str("next");
            let next_fn = self.read_prop_value(iter_v, a_next, self.frames.len())?;
            self.ctx.roots.push(next_fn);
            Ok(Some(IterState::Custom {
                iter_obj,
                next_fn,
                done: false,
            }))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn step_custom_iter(
        &mut self,
        iter_id: Option<usize>,
        iter_obj: ObjectHandle,
        next_fn: Value,
    ) -> Result<Option<Value>, VmError> {
        if let Some(id) = iter_id
            && matches!(
                self.iter_stack.get(id),
                Some(IterState::Custom { done: true, .. })
            )
        {
            return Ok(None);
        }
        if !is_callable(self.ctx, next_fn) {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("iterator next is not a function"),
                stack: String::new(),
            });
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(iter_obj));
        self.ctx.roots.push(next_fn);
        let out = (|| -> Result<Option<Value>, VmError> {
            let res = match self.invoke_callback(next_fn, Value::from_object(iter_obj), &[]) {
                Ok(v) => v,
                Err(e) => {
                    if let Some(id) = iter_id
                        && let Some(IterState::Custom { done: d, .. }) = self.iter_stack.get_mut(id)
                    {
                        *d = true;
                    }
                    return Err(e);
                }
            };
            self.ctx.roots.push(res);
            let Some(ro) = res.as_object() else {
                if let Some(id) = iter_id
                    && let Some(IterState::Custom { done, .. }) = self.iter_stack.get_mut(id)
                {
                    *done = true;
                }
                return Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("Iterator result is not an object"),
                    stack: String::new(),
                });
            };
            if let ObjectKind::Promise(pd) = &self.ctx.heap.get_object(ro)?.kind
                && pd.state == PromiseState::Rejected
            {
                let reason = pd.result;
                let (name, message) = if let Some(eh) = reason.as_object() {
                    if let ObjectKind::Error(e) = &self.ctx.heap.get_object(eh)?.kind {
                        let msg = self
                            .ctx
                            .heap
                            .get_string(e.message)
                            .map(|s| s.to_utf8_lossy())
                            .unwrap_or_default();
                        (String::from(e.kind.as_str()), msg)
                    } else {
                        let name_v = self
                            .ctx
                            .heap
                            .get_property(eh, negu_runtime::atom::well_known::NAME)
                            .unwrap_or(Value::UNDEFINED);
                        let msg_v = self
                            .ctx
                            .heap
                            .get_property(eh, negu_runtime::atom::well_known::MESSAGE)
                            .unwrap_or(Value::UNDEFINED);
                        let n = if name_v.is_undefined() || name_v.is_null() {
                            String::from("Error")
                        } else {
                            ops::to_string_lossy(&self.ctx.heap, name_v)
                        };
                        let m = if msg_v.is_undefined() {
                            ops::to_string_lossy(&self.ctx.heap, reason)
                        } else {
                            ops::to_string_lossy(&self.ctx.heap, msg_v)
                        };
                        (n, m)
                    }
                } else {
                    (
                        String::from("Error"),
                        ops::to_string_lossy(&self.ctx.heap, reason),
                    )
                };
                self.last_thrown = Some(reason);
                return Err(VmError::UncaughtException {
                    name,
                    message,
                    stack: String::new(),
                });
            }
            let a_done = self.ctx.atoms.intern_str("done");
            let a_val = self.ctx.atoms.intern_str("value");
            let done_v = match self.read_prop_value(res, a_done, self.frames.len()) {
                Ok(v) => v,
                Err(e) => {
                    if let Some(id) = iter_id
                        && let Some(IterState::Custom { done: d, .. }) = self.iter_stack.get_mut(id)
                    {
                        *d = true;
                    }
                    return Err(e);
                }
            };
            let done = ops::to_boolean(&self.ctx.heap, done_v);
            if done {
                if let Some(id) = iter_id
                    && let Some(IterState::Custom { done: d, .. }) = self.iter_stack.get_mut(id)
                {
                    *d = true;
                }
                Ok(None)
            } else {
                Ok(Some(self.read_prop_value(res, a_val, self.frames.len())?))
            }
        })();
        self.ctx.roots.close_scope(scope);
        out
    }

    pub(crate) fn close_iter(
        &mut self,
        id: usize,
        preserve_exception: bool,
    ) -> Result<(), VmError> {
        let iter_obj = match self.iter_stack.get_mut(id) {
            Some(IterState::Custom { iter_obj, done, .. }) if !*done => {
                *done = true;
                *iter_obj
            }
            _ => return Ok(()),
        };
        let saved_thrown = if preserve_exception {
            self.last_thrown.take()
        } else {
            None
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(iter_obj));
        let res = (|| -> Result<(), VmError> {
            let a_ret = self.ctx.atoms.intern_str("return");
            let ret_fn =
                self.read_prop_value(Value::from_object(iter_obj), a_ret, self.frames.len())?;
            if ret_fn.is_undefined() || ret_fn.is_null() {
                return Ok(());
            }
            self.ctx.roots.push(ret_fn);
            if !is_callable(self.ctx, ret_fn) {
                return Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("iterator return is not a function"),
                    stack: String::new(),
                });
            }
            let inner = self.invoke_callback(ret_fn, Value::from_object(iter_obj), &[])?;
            if !inner.is_object() {
                return Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("Iterator result is not an object"),
                    stack: String::new(),
                });
            }
            Ok(())
        })();
        self.ctx.roots.close_scope(scope);
        if preserve_exception {
            self.last_thrown = saved_thrown;
            Ok(())
        } else {
            res
        }
    }

    pub(crate) fn export_binding(&mut self, mod_id: u32, export_atom: AtomId, cell: Value) {
        let is_star = self
            .ctx
            .atoms
            .get_utf8_lossy(export_atom)
            .is_some_and(|s| s == "*");
        if is_star {
            let star_target = self
                .ctx
                .modern
                .as_mut()
                .and_then(|m| m.last_star_import.take());
            let default_atom = self.ctx.atoms.intern_str("default");
            if let Some((ns_h, src_mod_id)) = star_target
                && cell.as_object() == Some(ns_h)
            {
                let Some(modern) = self.ctx.modern.as_mut() else {
                    return;
                };
                let entries: Vec<(AtomId, Value)> = modern
                    .module_exports
                    .get(src_mod_id as usize)
                    .map(|m| {
                        m.iter()
                            .filter(|&(&k, _)| k != default_atom)
                            .map(|(&k, &v)| (k, v))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(table) = modern.module_exports.get_mut(mod_id as usize) {
                    for (k, v) in entries {
                        table.entry(k).or_insert(v);
                    }
                }
                return;
            }
            if let Some(oh) = cell.as_object() {
                let keys: Vec<AtomId> = self
                    .ctx
                    .heap
                    .own_property_names(oh, &self.ctx.atoms)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|&k| k != default_atom)
                    .collect();
                for k in keys {
                    if let Ok(v) = self.ctx.heap.get_property(oh, k)
                        && let Some(modern) = self.ctx.modern.as_mut()
                        && let Some(table) = modern.module_exports.get_mut(mod_id as usize)
                    {
                        table.entry(k).or_insert(v);
                    }
                }
                return;
            }
        }
        let existing_opt = self
            .ctx
            .modern
            .as_ref()
            .and_then(|m| m.module_exports.get(mod_id as usize))
            .and_then(|t| t.get(&export_atom).copied());
        // En ciclos `a <-> b`, `import_binding` puede haber pre-creado una celda
        // `Upvalue` compartida antes de que este módulo se evalúe; reutilizarla
        // conserva los live bindings entre ambos módulos.
        if let Some(existing_val) = existing_opt
            && let (Some(existing_oh), Some(new_oh)) = (existing_val.as_object(), cell.as_object())
            && existing_oh != new_oh
        {
            let new_inner = match self.ctx.heap.get_object(new_oh).ok().map(|o| &o.kind) {
                Some(ObjectKind::Upvalue(u)) => Some(*u),
                _ => None,
            };
            if let Some(val) = new_inner
                && let Ok(ObjectKind::Upvalue(eu)) = self
                    .ctx
                    .heap
                    .get_object_mut(existing_oh)
                    .map(|o| &mut o.kind)
            {
                *eu = val;
                if let Some(frame) = self.frames.last() {
                    let start = frame.reg_base;
                    let end = (start + frame.frame_size).min(self.regs.len());
                    for r in &mut self.regs[start..end] {
                        if r.as_object() == Some(new_oh) {
                            *r = existing_val;
                        }
                    }
                }
                if self.acc.as_object() == Some(new_oh) {
                    self.acc = existing_val;
                }
                return;
            }
        }
        if let Some(modern) = self.ctx.modern.as_mut()
            && let Some(table) = modern.module_exports.get_mut(mod_id as usize)
        {
            table.insert(export_atom, cell);
        }
    }

    pub(crate) fn import_binding(
        &mut self,
        owner_mod_id: u32,
        spec_atom: AtomId,
        export_atom: AtomId,
    ) -> Result<Value, VmError> {
        let spec = self.ctx.atoms.get_utf8_lossy(spec_atom).unwrap_or_default();
        let target_mod_id = self
            .ctx
            .resolve_module_spec(owner_mod_id, &spec)
            .or_else(|| self.ctx.cached_module_id(&spec));
        let Some(target_mod_id) = target_mod_id else {
            return Ok(Value::UNDEFINED);
        };
        let export_name = self
            .ctx
            .atoms
            .get_utf8_lossy(export_atom)
            .unwrap_or_default();
        if export_name.is_empty() {
            return Ok(Value::UNDEFINED);
        }
        if export_name == "*" {
            let scope = self.ctx.roots.open_scope();
            let res = (|| {
                let ns = self
                    .ctx
                    .heap
                    .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
                self.ctx.roots.push(Value::from_object(ns));
                let entries: Vec<(AtomId, Value)> = self
                    .ctx
                    .modern_mut()
                    .ok_or(VmError::InvalidBytecode)?
                    .module_exports
                    .get(target_mod_id as usize)
                    .map(|m| m.iter().map(|(&k, &v)| (k, v)).collect())
                    .unwrap_or_default();
                for (k_atom, cell_val) in entries {
                    let s = snap!(self);
                    let getter = push_internal_fn(
                        self.ctx,
                        "nsGet",
                        0,
                        native::MODULE_NS_GETTER,
                        vec![cell_val],
                        Some(&s),
                    )?;
                    self.ctx.roots.push(getter);
                    let acc = self
                        .ctx
                        .heap
                        .alloc_accessor(Some(getter), None, &roots!(self))?;
                    self.ctx.roots.push(Value::from_object(acc));
                    let attrs = PropertyAttrs(
                        PropertyAttrs::ENUMERABLE
                            | PropertyAttrs::CONFIGURABLE
                            | PropertyAttrs::ACCESSOR,
                    );
                    let _ = self.ctx.heap.define_property(
                        ns,
                        k_atom,
                        Value::from_object(acc),
                        attrs,
                        &roots!(self),
                    )?;
                }
                self.ctx
                    .modern_mut()
                    .ok_or(VmError::InvalidBytecode)?
                    .last_star_import = Some((ns, target_mod_id));
                Ok(Value::from_object(ns))
            })();
            self.ctx.roots.close_scope(scope);
            return res;
        }
        if let Some(existing) = self
            .ctx
            .modern
            .as_ref()
            .and_then(|m| m.module_exports.get(target_mod_id as usize))
            .and_then(|m| m.get(&export_atom).copied())
        {
            return Ok(existing);
        }
        // Pre-reservar celda compartida para ciclos `a <-> b`.
        let cell = self
            .ctx
            .heap
            .alloc_upvalue(Value::UNDEFINED, &roots!(self))?;
        let val = Value::from_object(cell);
        if let Some(table) = self
            .ctx
            .modern_mut()
            .ok_or(VmError::InvalidBytecode)?
            .module_exports
            .get_mut(target_mod_id as usize)
        {
            table.insert(export_atom, val);
        }
        Ok(val)
    }

    fn fn_upvalues(&self, fn_obj: ObjectHandle) -> Result<Vec<Value>, VmError> {
        match &self.ctx.heap.get_object(fn_obj)?.kind {
            ObjectKind::Function(fd) => Ok(fd.upvalues.to_vec()),
            _ => Err(VmError::TypeError),
        }
    }

    pub(crate) fn call_native_async_intl(
        &mut self,
        id: NativeFnId,
        fn_obj: ObjectHandle,
        this_val: Value,
        args: &[Value],
        stop_depth: usize,
    ) -> Option<Result<Value, VmError>> {
        let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
        let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        let res = match id {
            native::THENABLE_JOB => self.run_thenable_job(fn_obj),
            native::PROMISE_REACTION_JOB => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let (Some(child), Some(settled_val), Some(handler_v), Some(is_rej_v)) = (
                    uvs.first().copied().and_then(Value::as_object),
                    uvs.get(1).copied(),
                    uvs.get(2).copied(),
                    uvs.get(3).copied(),
                ) else {
                    return Some(Err(VmError::TypeError));
                };
                let handler = (!handler_v.is_undefined()).then_some(handler_v);
                let is_rej_state = handler.is_none() && is_rej_v.as_bool() == Some(true);
                let (out_val, is_reject) = match handler {
                    Some(cb) => {
                        let call_budget = self.budget;
                        match crate::call_function(
                            self.ctx,
                            cb,
                            Value::UNDEFINED,
                            &[settled_val],
                            call_budget,
                        ) {
                            Ok(v) => {
                                self.budget = self.ctx.last_budget_left;
                                (v, false)
                            }
                            Err(VmError::UncaughtException { name, message, .. }) => {
                                self.budget = self.ctx.last_budget_left;
                                let kind = match name.as_str() {
                                    "TypeError" => JsErrorKind::TypeError,
                                    "RangeError" => JsErrorKind::RangeError,
                                    "SyntaxError" => JsErrorKind::SyntaxError,
                                    "ReferenceError" => JsErrorKind::ReferenceError,
                                    "EvalError" => JsErrorKind::EvalError,
                                    "URIError" => JsErrorKind::URIError,
                                    _ => JsErrorKind::Error,
                                };
                                match negu_builtins::error::create(
                                    &mut self.ctx.heap,
                                    &self.ctx.atoms,
                                    &self.ctx.intrinsics,
                                    kind,
                                    &message,
                                    &roots!(self),
                                ) {
                                    Ok(eo) => (Value::from_object(eo), true),
                                    Err(_) => return Some(Err(VmError::OutOfMemory)),
                                }
                            }
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    None => (settled_val, is_rej_state),
                };
                let scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(out_val);
                self.ctx.roots.push(Value::from_object(child));
                let s = snap!(self);
                let r = if is_reject {
                    settle_promise_in_ctx(
                        self.ctx,
                        child,
                        PromiseState::Rejected,
                        out_val,
                        Some(&s),
                    )
                } else {
                    resolve_promise_in_ctx(self.ctx, child, out_val, Some(&s))
                };
                self.ctx.roots.close_scope(scope);
                r.map(|()| Value::UNDEFINED)
            }
            native::PROMISE_RESOLVE_FN | native::PROMISE_REJECT_FN => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let Some(promise) = uvs.first().copied().and_then(Value::as_object) else {
                    return Some(Err(VmError::TypeError));
                };
                if let Some(cell_h) = uvs.get(1).copied().and_then(Value::as_object)
                    && matches!(
                        self.ctx.heap.get_object(cell_h).map(|o| &o.kind),
                        Ok(ObjectKind::Upvalue(_))
                    )
                {
                    if self
                        .ctx
                        .heap
                        .get_upvalue(cell_h)
                        .ok()
                        .and_then(Value::as_bool)
                        == Some(true)
                    {
                        return Some(Ok(Value::UNDEFINED));
                    }
                    let _ = self.ctx.heap.set_upvalue(cell_h, Value::TRUE);
                }
                let s = snap!(self);
                let r = if id == native::PROMISE_RESOLVE_FN {
                    self.resolve_value(promise, arg0)
                } else {
                    settle_promise_in_ctx(self.ctx, promise, PromiseState::Rejected, arg0, Some(&s))
                };
                r.map(|()| Value::UNDEFINED)
            }
            native::ASYNC_GEN_RESUME_OK | native::ASYNC_GEN_RESUME_ERR => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let (Some(gen_h), Some(promise_h)) = (
                    uvs.first().copied().and_then(Value::as_object),
                    uvs.get(1).copied().and_then(Value::as_object),
                ) else {
                    return Some(Err(VmError::TypeError));
                };
                let is_throw = id == native::ASYNC_GEN_RESUME_ERR;
                let mut runner = Runner::<NANO> {
                    ctx: self.ctx,
                    budget: self.budget,
                    regs: Vec::new(),
                    frames: Vec::new(),
                    iter_stack: Vec::new(),
                    acc: Value::UNDEFINED,
                    temp: Value::UNDEFINED,
                    last_thrown: None,
                    skip_root_handlers: false,
                    active_joins: Vec::new(),
                    native_new_target: Value::UNDEFINED,
                };
                let r = runner.drive_async_gen(gen_h, promise_h, arg0, is_throw);
                self.budget = runner.budget;
                r.map(|()| Value::UNDEFINED)
            }
            native::ASYNC_RESUME_OK | native::ASYNC_RESUME_ERR => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let Some(gen_h) = uvs.first().copied().and_then(Value::as_object) else {
                    return Some(Err(VmError::TypeError));
                };
                let is_throw = id == native::ASYNC_RESUME_ERR;
                let mut runner = Runner::<NANO> {
                    ctx: self.ctx,
                    budget: self.budget,
                    regs: Vec::new(),
                    frames: Vec::new(),
                    iter_stack: Vec::new(),
                    acc: Value::UNDEFINED,
                    temp: Value::UNDEFINED,
                    last_thrown: None,
                    skip_root_handlers: false,
                    active_joins: Vec::new(),
                    native_new_target: Value::UNDEFINED,
                };
                let r = runner.drive_async(gen_h, arg0, is_throw);
                self.budget = runner.budget;
                r.map(|()| Value::UNDEFINED)
            }
            native::MODULE_NS_GETTER => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let cell_val = uvs.first().copied().unwrap_or(Value::UNDEFINED);
                if let Some(ch) = cell_val.as_object()
                    && matches!(
                        self.ctx.heap.get_object(ch).map(|o| &o.kind),
                        Ok(ObjectKind::Upvalue(_))
                    )
                {
                    return Some(self.ctx.heap.get_upvalue(ch).map_err(VmError::from));
                }
                Ok(cell_val)
            }
            native::PROMISE_FINALLY_OK => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let on_finally = uvs.first().copied().unwrap_or(Value::UNDEFINED);
                let call_budget = self.budget;
                let r =
                    crate::call_function(self.ctx, on_finally, Value::UNDEFINED, &[], call_budget);
                self.budget = self.ctx.last_budget_left;
                r.map(|_| arg0)
            }
            native::PROMISE_FINALLY_ERR => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let on_finally = uvs.first().copied().unwrap_or(Value::UNDEFINED);
                let call_budget = self.budget;
                if let Err(e) =
                    crate::call_function(self.ctx, on_finally, Value::UNDEFINED, &[], call_budget)
                {
                    self.budget = self.ctx.last_budget_left;
                    return Some(Err(e));
                }
                self.budget = self.ctx.last_budget_left;
                self.last_thrown = Some(arg0);
                Err(VmError::UncaughtException {
                    name: String::from("Error"),
                    message: ops::to_string_lossy(&self.ctx.heap, arg0),
                    stack: String::new(),
                })
            }
            native::PROMISE_CAP_EXECUTOR => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let (Some(res_cell), Some(rej_cell)) = (
                    uvs.first().copied().and_then(Value::as_object),
                    uvs.get(1).copied().and_then(Value::as_object),
                ) else {
                    return Some(Err(VmError::TypeError));
                };
                let prev_r = self
                    .ctx
                    .heap
                    .get_upvalue(res_cell)
                    .unwrap_or(Value::UNDEFINED);
                let prev_j = self
                    .ctx
                    .heap
                    .get_upvalue(rej_cell)
                    .unwrap_or(Value::UNDEFINED);
                if !prev_r.is_undefined() || !prev_j.is_undefined() {
                    return Some(Err(VmError::UncaughtException {
                        name: String::from("TypeError"),
                        message: String::from("Promise executor already called"),
                        stack: String::new(),
                    }));
                }
                let _ = self.ctx.heap.set_upvalue(res_cell, arg0);
                let _ = self.ctx.heap.set_upvalue(rej_cell, arg1);
                Ok(Value::UNDEFINED)
            }
            native::PROMISE_COMB_OK | native::PROMISE_COMB_ERR => {
                let uvs = match self.fn_upvalues(fn_obj) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                if uvs.len() < 9 {
                    return Some(Err(VmError::TypeError));
                }
                let out_v = uvs[0];
                let cap_resolve = uvs[1];
                let cap_reject = uvs[2];
                let Some(results) = uvs[3].as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let Some(rem_cell) = uvs[4].as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let elem_idx = uvs[5].as_number().unwrap_or(0.0) as usize;
                let mode = uvs[6].as_int32().unwrap_or(0) as u8;
                let is_intrinsic = uvs[7].as_bool() == Some(true);
                let Some(called_cell) = uvs[8].as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                if self
                    .ctx
                    .heap
                    .get_upvalue(called_cell)
                    .ok()
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    return Some(Ok(Value::UNDEFINED));
                }
                let _ = self.ctx.heap.set_upvalue(called_cell, Value::TRUE);
                let scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(arg0);
                self.ctx.roots.push(out_v);
                self.ctx.roots.push(cap_resolve);
                self.ctx.roots.push(cap_reject);
                self.ctx.roots.push(Value::from_object(results));
                let cb_res = (|| -> Result<Value, VmError> {
                    if id == native::PROMISE_COMB_OK {
                        match mode {
                            0 => {
                                self.ctx
                                    .heap
                                    .array_set(results, elem_idx, arg0, &roots!(self))?;
                                let left = self
                                    .ctx
                                    .heap
                                    .get_upvalue(rem_cell)?
                                    .as_number()
                                    .unwrap_or(1.0)
                                    as usize
                                    - 1;
                                self.ctx
                                    .heap
                                    .set_upvalue(rem_cell, Value::from_f64(left as f64))?;
                                if left == 0 {
                                    if is_intrinsic && let Some(oh) = out_v.as_object() {
                                        let s = snap!(self);
                                        resolve_promise_in_ctx(
                                            self.ctx,
                                            oh,
                                            Value::from_object(results),
                                            Some(&s),
                                        )?;
                                    } else {
                                        let call_budget = self.budget;
                                        let _ = crate::call_function(
                                            self.ctx,
                                            cap_resolve,
                                            Value::UNDEFINED,
                                            &[Value::from_object(results)],
                                            call_budget,
                                        )?;
                                        self.budget = self.ctx.last_budget_left;
                                    }
                                }
                            }
                            1 | 3 => {
                                if is_intrinsic && let Some(oh) = out_v.as_object() {
                                    let s = snap!(self);
                                    resolve_promise_in_ctx(self.ctx, oh, arg0, Some(&s))?;
                                } else {
                                    let call_budget = self.budget;
                                    let _ = crate::call_function(
                                        self.ctx,
                                        cap_resolve,
                                        Value::UNDEFINED,
                                        &[arg0],
                                        call_budget,
                                    )?;
                                    self.budget = self.ctx.last_budget_left;
                                }
                            }
                            _ => {
                                let obj = self.ctx.heap.alloc_ordinary(
                                    Some(self.ctx.intrinsics.object_proto),
                                    &roots!(self),
                                )?;
                                self.ctx.roots.push(Value::from_object(obj));
                                let a_st = self.ctx.atoms.intern_str("status");
                                let a_val = self.ctx.atoms.intern_str("value");
                                let st_s = self.ctx.heap.alloc_str("fulfilled", &roots!(self))?;
                                self.ctx.roots.push(Value::from_string(st_s));
                                self.ctx.heap.set_property(
                                    obj,
                                    a_st,
                                    Value::from_string(st_s),
                                    &roots!(self),
                                )?;
                                self.ctx
                                    .heap
                                    .set_property(obj, a_val, arg0, &roots!(self))?;
                                self.ctx.heap.array_set(
                                    results,
                                    elem_idx,
                                    Value::from_object(obj),
                                    &roots!(self),
                                )?;
                                let left = self
                                    .ctx
                                    .heap
                                    .get_upvalue(rem_cell)?
                                    .as_number()
                                    .unwrap_or(1.0)
                                    as usize
                                    - 1;
                                self.ctx
                                    .heap
                                    .set_upvalue(rem_cell, Value::from_f64(left as f64))?;
                                if left == 0 {
                                    if is_intrinsic && let Some(oh) = out_v.as_object() {
                                        let s = snap!(self);
                                        resolve_promise_in_ctx(
                                            self.ctx,
                                            oh,
                                            Value::from_object(results),
                                            Some(&s),
                                        )?;
                                    } else {
                                        let call_budget = self.budget;
                                        let _ = crate::call_function(
                                            self.ctx,
                                            cap_resolve,
                                            Value::UNDEFINED,
                                            &[Value::from_object(results)],
                                            call_budget,
                                        )?;
                                        self.budget = self.ctx.last_budget_left;
                                    }
                                }
                            }
                        }
                    } else {
                        match mode {
                            0 | 1 => {
                                if is_intrinsic && let Some(oh) = out_v.as_object() {
                                    let s = snap!(self);
                                    settle_promise_in_ctx(
                                        self.ctx,
                                        oh,
                                        PromiseState::Rejected,
                                        arg0,
                                        Some(&s),
                                    )?;
                                } else {
                                    let call_budget = self.budget;
                                    let _ = crate::call_function(
                                        self.ctx,
                                        cap_reject,
                                        Value::UNDEFINED,
                                        &[arg0],
                                        call_budget,
                                    )?;
                                    self.budget = self.ctx.last_budget_left;
                                }
                            }
                            2 => {
                                let obj = self.ctx.heap.alloc_ordinary(
                                    Some(self.ctx.intrinsics.object_proto),
                                    &roots!(self),
                                )?;
                                self.ctx.roots.push(Value::from_object(obj));
                                let a_st = self.ctx.atoms.intern_str("status");
                                let a_re = self.ctx.atoms.intern_str("reason");
                                let st_s = self.ctx.heap.alloc_str("rejected", &roots!(self))?;
                                self.ctx.roots.push(Value::from_string(st_s));
                                self.ctx.heap.set_property(
                                    obj,
                                    a_st,
                                    Value::from_string(st_s),
                                    &roots!(self),
                                )?;
                                self.ctx.heap.set_property(obj, a_re, arg0, &roots!(self))?;
                                self.ctx.heap.array_set(
                                    results,
                                    elem_idx,
                                    Value::from_object(obj),
                                    &roots!(self),
                                )?;
                                let left = self
                                    .ctx
                                    .heap
                                    .get_upvalue(rem_cell)?
                                    .as_number()
                                    .unwrap_or(1.0)
                                    as usize
                                    - 1;
                                self.ctx
                                    .heap
                                    .set_upvalue(rem_cell, Value::from_f64(left as f64))?;
                                if left == 0 {
                                    if is_intrinsic && let Some(oh) = out_v.as_object() {
                                        let s = snap!(self);
                                        resolve_promise_in_ctx(
                                            self.ctx,
                                            oh,
                                            Value::from_object(results),
                                            Some(&s),
                                        )?;
                                    } else {
                                        let call_budget = self.budget;
                                        let _ = crate::call_function(
                                            self.ctx,
                                            cap_resolve,
                                            Value::UNDEFINED,
                                            &[Value::from_object(results)],
                                            call_budget,
                                        )?;
                                        self.budget = self.ctx.last_budget_left;
                                    }
                                }
                            }
                            _ => {
                                self.ctx
                                    .heap
                                    .array_set(results, elem_idx, arg0, &roots!(self))?;
                                let left = self
                                    .ctx
                                    .heap
                                    .get_upvalue(rem_cell)?
                                    .as_number()
                                    .unwrap_or(1.0)
                                    as usize
                                    - 1;
                                self.ctx
                                    .heap
                                    .set_upvalue(rem_cell, Value::from_f64(left as f64))?;
                                if left == 0 {
                                    let s = snap!(self);
                                    let error = aggregate_rejection(self.ctx, results, Some(&s))?;
                                    if is_intrinsic && let Some(oh) = out_v.as_object() {
                                        let s = snap!(self);
                                        settle_promise_in_ctx(
                                            self.ctx,
                                            oh,
                                            PromiseState::Rejected,
                                            Value::from_object(error),
                                            Some(&s),
                                        )?;
                                    } else {
                                        let call_budget = self.budget;
                                        let _ = crate::call_function(
                                            self.ctx,
                                            cap_reject,
                                            Value::UNDEFINED,
                                            &[Value::from_object(error)],
                                            call_budget,
                                        )?;
                                        self.budget = self.ctx.last_budget_left;
                                    }
                                }
                            }
                        }
                    }
                    Ok(Value::UNDEFINED)
                })();
                self.ctx.roots.close_scope(scope);
                cb_res
            }
            native::PROMISE_CTOR => self.promise_ctor(arg0, stop_depth),
            native::PROMISE_RESOLVE => self.promise_resolve_static(arg0),
            native::PROMISE_REJECT => self.promise_reject_static(arg0),
            native::PROMISE_ALL => self.promise_combinator(this_val, arg0, 0, stop_depth),
            native::PROMISE_RACE => self.promise_combinator(this_val, arg0, 1, stop_depth),
            native::PROMISE_ALL_SETTLED => self.promise_combinator(this_val, arg0, 2, stop_depth),
            native::PROMISE_ANY => self.promise_combinator(this_val, arg0, 3, stop_depth),
            native::PROMISE_THEN => self.promise_then(this_val, arg0, arg1),
            native::PROMISE_CATCH => self.promise_then(this_val, Value::UNDEFINED, arg0),
            native::PROMISE_FINALLY => self.promise_finally(this_val, arg0),

            native::GEN_NEXT => {
                let Some(gh) = this_val.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let is_async_gen = matches!(
                    &self.ctx.heap.get_object(gh).map(|o| &o.kind),
                    Ok(ObjectKind::Generator(gd)) if gd.is_async_gen
                );
                if is_async_gen {
                    let res = (|| {
                        let p = self.ctx.heap.alloc_promise(
                            Some(self.ctx.intrinsics.modern()?.promise_proto),
                            &roots!(self),
                        )?;
                        self.drive_async_gen(gh, p, arg0, false)?;
                        Ok(Value::from_object(p))
                    })();
                    return Some(res);
                }
                match self.resume_generator_raw(gh, arg0, false) {
                    Ok(ResumeOutcome::AlreadyRunning) => self
                        .throw_new_error(
                            JsErrorKind::TypeError,
                            "Generator is already running",
                            stop_depth,
                        )
                        .map(|_| Value::UNDEFINED),
                    Ok(ResumeOutcome::Stepped(v, done)) => {
                        let s = snap!(self);
                        make_iter_result(self.ctx, v, done, Some(&s))
                    }
                    Err(VmError::UncaughtException { name, message, .. }) => {
                        let kind = match name.as_str() {
                            "TypeError" => JsErrorKind::TypeError,
                            "RangeError" => JsErrorKind::RangeError,
                            "SyntaxError" => JsErrorKind::SyntaxError,
                            "ReferenceError" => JsErrorKind::ReferenceError,
                            "EvalError" => JsErrorKind::EvalError,
                            "URIError" => JsErrorKind::URIError,
                            _ => JsErrorKind::Error,
                        };
                        self.throw_new_error(kind, &message, stop_depth)
                            .map(|_| Value::UNDEFINED)
                    }
                    Err(e) => Err(e),
                }
            }
            native::GEN_RETURN => {
                let Some(gh) = this_val.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let is_async_gen = matches!(
                    &self.ctx.heap.get_object(gh).map(|o| &o.kind),
                    Ok(ObjectKind::Generator(gd)) if gd.is_async_gen
                );
                if let Ok(ObjectKind::Generator(gd)) =
                    self.ctx.heap.get_object_mut(gh).map(|o| &mut o.kind)
                {
                    gd.state = GeneratorState::Completed;
                }
                let s = snap!(self);
                let iter_res = make_iter_result(self.ctx, arg0, true, Some(&s));
                if is_async_gen {
                    let res = (|| {
                        let v = iter_res?;
                        let p = self.ctx.heap.alloc_promise(
                            Some(self.ctx.intrinsics.modern()?.promise_proto),
                            &roots!(self),
                        )?;
                        let s = snap!(self);
                        resolve_promise_in_ctx(self.ctx, p, v, Some(&s))?;
                        Ok(Value::from_object(p))
                    })();
                    return Some(res);
                }
                iter_res
            }
            native::GEN_THROW => {
                let Some(gh) = this_val.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let is_async_gen = matches!(
                    &self.ctx.heap.get_object(gh).map(|o| &o.kind),
                    Ok(ObjectKind::Generator(gd)) if gd.is_async_gen
                );
                if is_async_gen {
                    let res = (|| {
                        let p = self.ctx.heap.alloc_promise(
                            Some(self.ctx.intrinsics.modern()?.promise_proto),
                            &roots!(self),
                        )?;
                        self.drive_async_gen(gh, p, arg0, true)?;
                        Ok(Value::from_object(p))
                    })();
                    return Some(res);
                }
                match self.resume_generator_raw(gh, arg0, true) {
                    Ok(ResumeOutcome::AlreadyRunning) => self
                        .throw_new_error(
                            JsErrorKind::TypeError,
                            "Generator is already running",
                            stop_depth,
                        )
                        .map(|_| Value::UNDEFINED),
                    Ok(ResumeOutcome::Stepped(v, done)) => {
                        let s = snap!(self);
                        make_iter_result(self.ctx, v, done, Some(&s))
                    }
                    Err(VmError::UncaughtException { name, message, .. }) => {
                        let kind = match name.as_str() {
                            "TypeError" => JsErrorKind::TypeError,
                            "RangeError" => JsErrorKind::RangeError,
                            "SyntaxError" => JsErrorKind::SyntaxError,
                            "ReferenceError" => JsErrorKind::ReferenceError,
                            "EvalError" => JsErrorKind::EvalError,
                            "URIError" => JsErrorKind::URIError,
                            _ => JsErrorKind::Error,
                        };
                        self.throw_new_error(kind, &message, stop_depth)
                            .map(|_| Value::UNDEFINED)
                    }
                    Err(e) => Err(e),
                }
            }
            native::GEN_SELF_ITER => Ok(this_val),

            #[cfg(feature = "intl")]
            native::INTL_GET_CANONICAL_LOCALES => self.intl_canonical_locales(arg0, stop_depth),
            #[cfg(feature = "intl")]
            native::INTL_LOCALE_CTOR => self.intl_locale_ctor(arg0, stop_depth),
            #[cfg(feature = "intl")]
            native::INTL_LOCALE_TO_STRING => self.intl_locale_to_string(this_val),
            #[cfg(feature = "intl")]
            native::INTL_NUMBER_FORMAT_CTOR => self.intl_nf_ctor(arg0, arg1),
            #[cfg(feature = "intl")]
            native::INTL_NF_FORMAT => self.intl_nf_format(this_val, arg0),
            #[cfg(feature = "intl")]
            native::INTL_COLLATOR_CTOR => self.intl_collator_ctor(arg0, arg1),
            #[cfg(feature = "intl")]
            native::INTL_COLLATOR_COMPARE => self.intl_collator_compare(this_val, arg0, arg1),
            #[cfg(feature = "intl")]
            native::INTL_PLURAL_RULES_CTOR => self.intl_pr_ctor(arg0, arg1),
            #[cfg(feature = "intl")]
            native::INTL_PR_SELECT => self.intl_pr_select(this_val, arg0),
            #[cfg(feature = "intl")]
            native::INTL_RESOLVED_OPTIONS => self.intl_resolved_options(this_val),
            _ => return None,
        };
        Some(res)
    }

    fn promise_ctor(&mut self, executor: Value, stop_depth: usize) -> Result<Value, VmError> {
        if !is_callable(self.ctx, executor) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Promise requiere una función ejecutora",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.modern()?.promise_proto,
            )?;
            let promise = self.ctx.heap.alloc_promise(Some(proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(promise));
            let s = snap!(self);
            let (resolve_fn, reject_fn) = make_resolve_reject(self.ctx, promise, Some(&s))?;
            self.ctx.roots.push(resolve_fn);
            self.ctx.roots.push(reject_fn);
            match self.invoke_callback(executor, Value::UNDEFINED, &[resolve_fn, reject_fn]) {
                Ok(_) => {}
                Err(VmError::UncaughtException { name, message, .. }) => {
                    let kind = match name.as_str() {
                        "TypeError" => JsErrorKind::TypeError,
                        "RangeError" => JsErrorKind::RangeError,
                        "SyntaxError" => JsErrorKind::SyntaxError,
                        "ReferenceError" => JsErrorKind::ReferenceError,
                        "EvalError" => JsErrorKind::EvalError,
                        "URIError" => JsErrorKind::URIError,
                        _ => JsErrorKind::Error,
                    };
                    let eo = negu_builtins::error::create(
                        &mut self.ctx.heap,
                        &self.ctx.atoms,
                        &self.ctx.intrinsics,
                        kind,
                        &message,
                        &roots!(self),
                    )
                    .map_err(|_| VmError::OutOfMemory)?;
                    self.ctx.roots.push(Value::from_object(eo));
                    let s = snap!(self);
                    settle_promise_in_ctx(
                        self.ctx,
                        promise,
                        PromiseState::Rejected,
                        Value::from_object(eo),
                        Some(&s),
                    )?;
                }
                Err(e) => return Err(e),
            }
            Ok(Value::from_object(promise))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn resolve_value(&mut self, promise: ObjectHandle, val: Value) -> Result<(), VmError> {
        if let Some(oh) = val.as_object()
            && !matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Promise(_))
        {
            let key = self.ctx.atoms.intern_str("then");
            let then = match self.read_prop_value(val, key, self.frames.len()) {
                Ok(v) => v,
                Err(e @ VmError::UncaughtException { .. }) => {
                    let reason = self.last_thrown.take().ok_or(e)?;
                    let s = snap!(self);
                    return settle_promise_in_ctx(
                        self.ctx,
                        promise,
                        PromiseState::Rejected,
                        reason,
                        Some(&s),
                    );
                }
                Err(e) => return Err(e),
            };
            if is_callable(self.ctx, then) {
                let s = snap!(self);
                let job = push_internal_fn(
                    self.ctx,
                    "resolveThenable",
                    0,
                    native::THENABLE_JOB,
                    vec![Value::from_object(promise), val, then],
                    Some(&s),
                )?;
                return self.ctx.enqueue_job(job, Value::UNDEFINED, Vec::new());
            }
        }
        let s = snap!(self);
        resolve_promise_in_ctx(self.ctx, promise, val, Some(&s))
    }

    fn run_thenable_job(&mut self, job: ObjectHandle) -> Result<Value, VmError> {
        let captures = self.fn_upvalues(job)?;
        let &[promise, receiver, then] = captures.as_slice() else {
            return Err(VmError::TypeError);
        };
        let promise = promise.as_object().ok_or(VmError::TypeError)?;
        let s = snap!(self);
        let (resolve, reject) = make_resolve_reject(self.ctx, promise, Some(&s))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(resolve);
        self.ctx.roots.push(reject);
        let result = (|| {
            match self.invoke_callback(then, receiver, &[resolve, reject]) {
                Ok(_) => {}
                Err(e @ VmError::UncaughtException { .. }) => {
                    let reason = self.last_thrown.take().ok_or(e)?;
                    self.ctx.roots.push(reason);
                    self.invoke_callback(reject, Value::UNDEFINED, &[reason])?;
                }
                Err(e) => return Err(e),
            }
            Ok(Value::UNDEFINED)
        })();
        self.ctx.roots.close_scope(scope);
        result
    }

    fn promise_resolve_static(&mut self, val: Value) -> Result<Value, VmError> {
        if let Some(oh) = val.as_object()
            && matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Promise(_))
        {
            return Ok(val);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(val);
        let res = (|| {
            let p = self.ctx.heap.alloc_promise(
                Some(self.ctx.intrinsics.modern()?.promise_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(p));
            self.resolve_value(p, val)?;
            Ok(Value::from_object(p))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn promise_reject_static(&mut self, reason: Value) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(reason);
        let res = (|| {
            let p = self.ctx.heap.alloc_promise(
                Some(self.ctx.intrinsics.modern()?.promise_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(p));
            let s = snap!(self);
            settle_promise_in_ctx(self.ctx, p, PromiseState::Rejected, reason, Some(&s))?;
            Ok(Value::from_object(p))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn promise_then(
        &mut self,
        this_val: Value,
        on_ful: Value,
        on_rej: Value,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let f_cb = if is_callable(self.ctx, on_ful) {
            Some(on_ful)
        } else {
            None
        };
        let r_cb = if is_callable(self.ctx, on_rej) {
            Some(on_rej)
        } else {
            None
        };
        let s = snap!(self);
        let child = attach_then_in_ctx(self.ctx, oh, f_cb, r_cb, Some(&s))?;
        Ok(Value::from_object(child))
    }

    fn promise_finally(&mut self, this_val: Value, on_finally: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        if !is_callable(self.ctx, on_finally) {
            return self.promise_then(this_val, Value::UNDEFINED, Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(oh));
        self.ctx.roots.push(on_finally);
        let res = (|| {
            let s = snap!(self);
            let cb1 = push_internal_fn(
                self.ctx,
                "finallyOk",
                1,
                native::PROMISE_FINALLY_OK,
                vec![on_finally],
                Some(&s),
            )?;
            self.ctx.roots.push(cb1);
            let s = snap!(self);
            let cb2 = push_internal_fn(
                self.ctx,
                "finallyErr",
                1,
                native::PROMISE_FINALLY_ERR,
                vec![on_finally],
                Some(&s),
            )?;
            self.ctx.roots.push(cb2);
            let s = snap!(self);
            let child = attach_then_in_ctx(self.ctx, oh, Some(cb1), Some(cb2), Some(&s))?;
            Ok(Value::from_object(child))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn vm_err_to_reason(&mut self, err: VmError) -> Result<Value, VmError> {
        if let Some(exc) = self.last_thrown.take() {
            return Ok(exc);
        }
        let (kind, msg) = match err {
            VmError::UncaughtException { name, message, .. } => {
                let k = match name.as_str() {
                    "TypeError" => JsErrorKind::TypeError,
                    "RangeError" => JsErrorKind::RangeError,
                    "SyntaxError" => JsErrorKind::SyntaxError,
                    "ReferenceError" => JsErrorKind::ReferenceError,
                    "EvalError" => JsErrorKind::EvalError,
                    "URIError" => JsErrorKind::URIError,
                    _ => JsErrorKind::Error,
                };
                (k, message)
            }
            VmError::TypeError => (JsErrorKind::TypeError, String::from("TypeError")),
            VmError::StackOverflow => (
                JsErrorKind::RangeError,
                String::from("Maximum call stack size exceeded"),
            ),
            other => return Err(other),
        };
        let eo = negu_builtins::error::create(
            &mut self.ctx.heap,
            &self.ctx.atoms,
            &self.ctx.intrinsics,
            kind,
            &msg,
            &roots!(self),
        )
        .map_err(|_| VmError::OutOfMemory)?;
        Ok(Value::from_object(eo))
    }

    fn new_promise_capability(
        &mut self,
        ctor: Value,
        stop_depth: usize,
    ) -> Result<Option<(Value, Value, Value, bool)>, VmError> {
        if !ctor.is_object() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Promise constructor must be an object",
                stop_depth,
            )?;
            return Ok(None);
        }
        let a_prom = self.ctx.atoms.intern_str("Promise");
        let intrinsic_prom = self
            .ctx
            .heap
            .get_own_property(self.ctx.intrinsics.global_obj, a_prom)?;
        if intrinsic_prom.map(Value::raw_bits) == Some(ctor.raw_bits()) {
            let out = self.ctx.heap.alloc_promise(
                Some(self.ctx.intrinsics.modern()?.promise_proto),
                &roots!(self),
            )?;
            let out_v = Value::from_object(out);
            self.ctx.roots.push(out_v);
            let s = snap!(self);
            let (res_fn, rej_fn) = make_resolve_reject(self.ctx, out, Some(&s))?;
            self.ctx.roots.push(res_fn);
            self.ctx.roots.push(rej_fn);
            return Ok(Some((out_v, res_fn, rej_fn, true)));
        }
        if !is_callable(self.ctx, ctor) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Promise constructor is not callable",
                stop_depth,
            )?;
            return Ok(None);
        }
        let res_cell = self
            .ctx
            .heap
            .alloc_upvalue(Value::UNDEFINED, &roots!(self))?;
        self.ctx.roots.push(Value::from_object(res_cell));
        let rej_cell = self
            .ctx
            .heap
            .alloc_upvalue(Value::UNDEFINED, &roots!(self))?;
        self.ctx.roots.push(Value::from_object(rej_cell));
        let s = snap!(self);
        let executor = push_internal_fn(
            self.ctx,
            "getCapabilitiesExecutor",
            2,
            native::PROMISE_CAP_EXECUTOR,
            vec![Value::from_object(res_cell), Value::from_object(rej_cell)],
            Some(&s),
        )?;
        self.ctx.roots.push(executor);
        let out_v = self.invoke_function(ctor, Value::UNDEFINED, &[executor], true)?;
        self.ctx.roots.push(out_v);
        let res_fn = self.ctx.heap.get_upvalue(res_cell)?;
        let rej_fn = self.ctx.heap.get_upvalue(rej_cell)?;
        if !is_callable(self.ctx, res_fn) || !is_callable(self.ctx, rej_fn) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Promise resolve or reject function is not callable",
                stop_depth,
            )?;
            return Ok(None);
        }
        self.ctx.roots.push(res_fn);
        self.ctx.roots.push(rej_fn);
        Ok(Some((out_v, res_fn, rej_fn, false)))
    }

    fn promise_combinator(
        &mut self,
        ctor: Value,
        iterable: Value,
        mode: u8,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(ctor);
        self.ctx.roots.push(iterable);
        let res = (|| {
            let Some((out_v, cap_resolve, cap_reject, is_intrinsic)) =
                self.new_promise_capability(ctor, stop_depth)?
            else {
                return Ok(Value::UNDEFINED);
            };
            let reject_with = |s: &mut Self, err: VmError| -> Result<Value, VmError> {
                let reason = s.vm_err_to_reason(err)?;
                s.ctx.roots.push(reason);
                if is_intrinsic && let Some(oh) = out_v.as_object() {
                    let sn = snap!(s);
                    settle_promise_in_ctx(s.ctx, oh, PromiseState::Rejected, reason, Some(&sn))?;
                } else {
                    let _ = s.invoke_callback(cap_reject, Value::UNDEFINED, &[reason])?;
                }
                Ok(out_v)
            };
            let resolve_out = |s: &mut Self, val: Value| -> Result<(), VmError> {
                if is_intrinsic && let Some(oh) = out_v.as_object() {
                    let sn = snap!(s);
                    resolve_promise_in_ctx(s.ctx, oh, val, Some(&sn))?;
                } else {
                    let _ = s.invoke_callback(cap_resolve, Value::UNDEFINED, &[val])?;
                }
                Ok(())
            };
            let a_resolve = self.ctx.atoms.intern_str("resolve");
            let saved_depth = self.frames.len();
            let saved_pc = self.frames.last().map(|f| f.pc);
            let prom_resolve = match self.read_prop_value(ctor, a_resolve, saved_depth) {
                Ok(v) => {
                    if self.frames.len() != saved_depth
                        || self.frames.last().map(|f| f.pc) != saved_pc
                    {
                        let reason = self.last_thrown.take().unwrap_or(Value::UNDEFINED);
                        return reject_with(
                            self,
                            VmError::UncaughtException {
                                name: String::from("Error"),
                                message: ops::to_string_lossy(&self.ctx.heap, reason),
                                stack: String::new(),
                            },
                        );
                    }
                    v
                }
                Err(e) => return reject_with(self, e),
            };
            if !is_callable(self.ctx, prom_resolve) {
                return reject_with(
                    self,
                    VmError::UncaughtException {
                        name: String::from("TypeError"),
                        message: String::from("Promise resolve is not a function"),
                        stack: String::new(),
                    },
                );
            }
            self.ctx.roots.push(prom_resolve);

            let iter_state = match self.for_of_init(iterable) {
                Ok(st) => st,
                Err(e) => return reject_with(self, e),
            };
            let iter_id = self.iter_stack.len();
            self.iter_stack.push(iter_state);

            let results = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(results));
            let rem_cell = self
                .ctx
                .heap
                .alloc_upvalue(Value::from_f64(1.0), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(rem_cell));
            let a_then = self.ctx.atoms.intern_str("then");
            let mut idx = 0usize;
            loop {
                if self.budget == 0 {
                    self.iter_stack.pop();
                    return Err(VmError::BudgetExceeded);
                }
                self.budget -= 1;
                if (idx & 0xFF) == 0 {
                    self.check_interrupt()?;
                }
                let next_res = match self.iter_stack.get(iter_id).cloned() {
                    Some(IterState::Custom {
                        iter_obj,
                        next_fn,
                        done,
                    }) => {
                        if done {
                            Ok(None)
                        } else {
                            self.step_custom_iter(Some(iter_id), iter_obj, next_fn)
                        }
                    }
                    Some(IterState::Values { items, idx: i }) => {
                        if i < items.len() {
                            if let Some(IterState::Values { idx: p, .. }) =
                                self.iter_stack.get_mut(iter_id)
                            {
                                *p += 1;
                            }
                            Ok(Some(items[i]))
                        } else {
                            Ok(None)
                        }
                    }
                    Some(IterState::Array { obj, idx: i }) => {
                        let len = self.ctx.heap.array_len(obj).unwrap_or(0);
                        if i < len {
                            if let Some(IterState::Array { idx: p, .. }) =
                                self.iter_stack.get_mut(iter_id)
                            {
                                *p += 1;
                            }
                            match self.ctx.heap.array_get(obj, i) {
                                Ok(v) => Ok(Some(if v.is_hole() { Value::UNDEFINED } else { v })),
                                Err(e) => Err(VmError::from(e)),
                            }
                        } else {
                            Ok(None)
                        }
                    }
                    Some(IterState::String { str_h, idx: i }) => {
                        match self
                            .ctx
                            .heap
                            .flatten_string(str_h)
                            .map(|s| s.to_utf16_vec())
                        {
                            Ok(units) => {
                                if let Some((chunk, next_idx)) =
                                    negu_builtins::string::next_utf16_codepoint(&units, i)
                                {
                                    if let Some(IterState::String { idx: p, .. }) =
                                        self.iter_stack.get_mut(iter_id)
                                    {
                                        *p = next_idx;
                                    }
                                    match self.ctx.heap.alloc_string(
                                        negu_runtime::JsString::from_utf16(chunk),
                                        &roots!(self),
                                    ) {
                                        Ok(st) => Ok(Some(Value::from_string(st))),
                                        Err(e) => Err(VmError::from(e)),
                                    }
                                } else {
                                    Ok(None)
                                }
                            }
                            Err(e) => Err(VmError::from(e)),
                        }
                    }
                    _ => Ok(None),
                };
                let item = match next_res {
                    Ok(Some(v)) => v,
                    Ok(None) => break,
                    Err(e) => {
                        self.iter_stack.truncate(iter_id);
                        return reject_with(self, e);
                    }
                };
                let iter_scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(item);
                let step_res = (|| -> Result<(), VmError> {
                    self.ctx
                        .heap
                        .array_push(results, Value::UNDEFINED, &roots!(self))?;
                    let next_p = self.invoke_callback(prom_resolve, ctor, &[item])?;
                    self.ctx.roots.push(next_p);
                    let cur_rem = self
                        .ctx
                        .heap
                        .get_upvalue(rem_cell)?
                        .as_number()
                        .unwrap_or(1.0);
                    self.ctx
                        .heap
                        .set_upvalue(rem_cell, Value::from_f64(cur_rem + 1.0))?;
                    let called_cell = self.ctx.heap.alloc_upvalue(Value::FALSE, &roots!(self))?;
                    self.ctx.roots.push(Value::from_object(called_cell));
                    let comb_uvs = vec![
                        out_v,
                        cap_resolve,
                        cap_reject,
                        Value::from_object(results),
                        Value::from_object(rem_cell),
                        Value::from_f64(idx as f64),
                        Value::from_int32(mode as i32),
                        Value::from_bool(is_intrinsic),
                        Value::from_object(called_cell),
                    ];
                    let s = snap!(self);
                    let on_ful = push_internal_fn(
                        self.ctx,
                        "combOk",
                        1,
                        native::PROMISE_COMB_OK,
                        comb_uvs.clone(),
                        Some(&s),
                    )?;
                    self.ctx.roots.push(on_ful);
                    let s = snap!(self);
                    let on_rej = push_internal_fn(
                        self.ctx,
                        "combErr",
                        1,
                        native::PROMISE_COMB_ERR,
                        comb_uvs,
                        Some(&s),
                    )?;
                    self.ctx.roots.push(on_rej);
                    let then_fn = self.read_prop_value(next_p, a_then, self.frames.len())?;
                    if !is_callable(self.ctx, then_fn) {
                        return Err(VmError::UncaughtException {
                            name: String::from("TypeError"),
                            message: String::from("then is not a function"),
                            stack: String::new(),
                        });
                    }
                    let (f_arg, r_arg) = if mode == 1 {
                        (cap_resolve, cap_reject)
                    } else if mode == 0 {
                        (on_ful, cap_reject)
                    } else if mode == 3 {
                        (cap_resolve, on_rej)
                    } else {
                        (on_ful, on_rej)
                    };
                    let _ = self.invoke_callback(then_fn, next_p, &[f_arg, r_arg])?;
                    Ok(())
                })();
                self.ctx.roots.close_scope(iter_scope);
                if let Err(e) = step_res {
                    let _ = self.close_iter(iter_id, true);
                    self.iter_stack.truncate(iter_id);
                    return reject_with(self, e);
                }
                idx += 1;
            }
            self.iter_stack.truncate(iter_id);
            let left = self
                .ctx
                .heap
                .get_upvalue(rem_cell)?
                .as_number()
                .unwrap_or(1.0) as usize
                - 1;
            self.ctx
                .heap
                .set_upvalue(rem_cell, Value::from_f64(left as f64))?;
            if left == 0 {
                if mode == 0 || mode == 2 {
                    if let Err(e) = resolve_out(self, Value::from_object(results)) {
                        return reject_with(self, e);
                    }
                } else if mode == 3 {
                    let s = snap!(self);
                    let eo = aggregate_rejection(self.ctx, results, Some(&s))?;
                    self.ctx.roots.push(Value::from_object(eo));
                    if is_intrinsic && let Some(oh) = out_v.as_object() {
                        let sn = snap!(self);
                        settle_promise_in_ctx(
                            self.ctx,
                            oh,
                            PromiseState::Rejected,
                            Value::from_object(eo),
                            Some(&sn),
                        )?;
                    } else {
                        let _ = self.invoke_callback(
                            cap_reject,
                            Value::UNDEFINED,
                            &[Value::from_object(eo)],
                        )?;
                    }
                }
            }
            Ok(out_v)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[cfg(feature = "intl")]
    fn intl_canonical_locales(&mut self, arg0: Value, stop_depth: usize) -> Result<Value, VmError> {
        let mut raw_list = Vec::new();
        if let Some(oh) = arg0.as_object()
            && let Ok(len) = self.ctx.heap.array_len(oh)
        {
            for i in 0..len {
                raw_list.push(ops::to_string_lossy(
                    &self.ctx.heap,
                    self.ctx.heap.array_get(oh, i)?,
                ));
            }
        } else if !arg0.is_undefined() {
            raw_list.push(ops::to_string_lossy(&self.ctx.heap, arg0));
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            for raw in raw_list {
                match negu_builtins::intl::canonicalize_locale(&raw) {
                    Ok(c) => {
                        let sh = self.ctx.heap.alloc_str(&c, &roots!(self))?;
                        self.ctx
                            .heap
                            .array_push(arr, Value::from_string(sh), &roots!(self))?;
                    }
                    Err(msg) => {
                        self.throw_new_error(JsErrorKind::RangeError, msg, stop_depth)?;
                        return Ok(Value::UNDEFINED);
                    }
                }
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[cfg(feature = "intl")]
    fn intl_locale_ctor(&mut self, arg0: Value, stop_depth: usize) -> Result<Value, VmError> {
        let raw = ops::to_string_lossy(&self.ctx.heap, arg0);
        let canon = match negu_builtins::intl::canonicalize_locale(&raw) {
            Ok(c) => c,
            Err(msg) => {
                self.throw_new_error(JsErrorKind::RangeError, msg, stop_depth)?;
                return Ok(Value::UNDEFINED);
            }
        };
        let (lang, script, region) = negu_builtins::intl::split_locale(&canon);
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let obj = self.ctx.heap.alloc_ordinary(
                Some(self.ctx.intrinsics.modern()?.intl_locale_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(obj));
            let set_s = |s: &mut Self, k: &str, v: &str| -> Result<(), VmError> {
                let a = s.ctx.atoms.intern_str(k);
                let h = s.ctx.heap.alloc_str(v, &roots!(s))?;
                s.ctx
                    .heap
                    .set_property(obj, a, Value::from_string(h), &roots!(s))?;
                Ok(())
            };
            set_s(self, "baseName", &canon)?;
            set_s(self, "language", &lang)?;
            if let Some(sc) = script {
                set_s(self, "script", &sc)?;
            }
            if let Some(rg) = region {
                set_s(self, "region", &rg)?;
            }
            Ok(Value::from_object(obj))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[cfg(feature = "intl")]
    fn intl_locale_to_string(&mut self, this_val: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let a = self.ctx.atoms.intern_str("baseName");
        Ok(self.ctx.heap.get_property(oh, a)?)
    }

    #[cfg(feature = "intl")]
    fn intl_nf_ctor(&mut self, loc_v: Value, opts_v: Value) -> Result<Value, VmError> {
        let loc = if loc_v.is_undefined() {
            String::from("en-US")
        } else {
            negu_builtins::intl::canonicalize_locale(&ops::to_string_lossy(&self.ctx.heap, loc_v))
                .unwrap_or_else(|_| String::from("en-US"))
        };
        let mut style = String::from("decimal");
        let mut currency = String::new();
        let mut min_frac = 0i32;
        let mut max_frac = 3i32;
        let mut use_grouping = true;
        if let Some(opts) = opts_v.as_object() {
            let a_st = self.ctx.atoms.intern_str("style");
            let sv = self.ctx.heap.get_property(opts, a_st)?;
            if !sv.is_undefined() {
                style = ops::to_string_lossy(&self.ctx.heap, sv);
            }
            let a_cur = self.ctx.atoms.intern_str("currency");
            let cv = self.ctx.heap.get_property(opts, a_cur)?;
            if !cv.is_undefined() {
                currency = ops::to_string_lossy(&self.ctx.heap, cv).to_ascii_uppercase();
                if min_frac == 0 {
                    min_frac = 2;
                    max_frac = 2;
                }
            }
            let a_min = self.ctx.atoms.intern_str("minimumFractionDigits");
            let mv = self.ctx.heap.get_property(opts, a_min)?;
            if !mv.is_undefined() {
                min_frac = ops::to_number(&self.ctx.heap, mv).max(0.0) as i32;
            }
            let a_max = self.ctx.atoms.intern_str("maximumFractionDigits");
            let xv = self.ctx.heap.get_property(opts, a_max)?;
            if !xv.is_undefined() {
                max_frac = ops::to_number(&self.ctx.heap, xv).max(0.0) as i32;
            }
            let a_grp = self.ctx.atoms.intern_str("useGrouping");
            let gv = self.ctx.heap.get_property(opts, a_grp)?;
            if !gv.is_undefined() {
                use_grouping = ops::to_boolean(&self.ctx.heap, gv);
            }
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let obj = self.ctx.heap.alloc_ordinary(
                Some(self.ctx.intrinsics.modern()?.intl_number_format_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(obj));
            let a_loc = self.ctx.atoms.intern_str("_locale");
            let a_st = self.ctx.atoms.intern_str("_style");
            let a_cur = self.ctx.atoms.intern_str("_currency");
            let a_min = self.ctx.atoms.intern_str("_minFrac");
            let a_max = self.ctx.atoms.intern_str("_maxFrac");
            let a_grp = self.ctx.atoms.intern_str("_grouping");
            let lh = self.ctx.heap.alloc_str(&loc, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(lh));
            let sh = self.ctx.heap.alloc_str(&style, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(sh));
            let ch = self.ctx.heap.alloc_str(&currency, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(ch));
            self.ctx
                .heap
                .set_property(obj, a_loc, Value::from_string(lh), &roots!(self))?;
            self.ctx
                .heap
                .set_property(obj, a_st, Value::from_string(sh), &roots!(self))?;
            self.ctx
                .heap
                .set_property(obj, a_cur, Value::from_string(ch), &roots!(self))?;
            self.ctx
                .heap
                .set_property(obj, a_min, Value::from_int32(min_frac), &roots!(self))?;
            self.ctx.heap.set_property(
                obj,
                a_max,
                Value::from_int32(max_frac.max(min_frac)),
                &roots!(self),
            )?;
            self.ctx.heap.set_property(
                obj,
                a_grp,
                Value::from_bool(use_grouping),
                &roots!(self),
            )?;
            Ok(Value::from_object(obj))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[cfg(feature = "intl")]
    fn intl_nf_format(&mut self, this_val: Value, arg0: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let get_s = |s: &Self, k: &str| {
            s.ctx
                .atoms
                .lookup_str(k)
                .and_then(|a| s.ctx.heap.get_property(oh, a).ok())
                .map(|v| ops::to_string_lossy(&s.ctx.heap, v))
                .unwrap_or_default()
        };
        let loc = get_s(self, "_locale");
        let style = get_s(self, "_style");
        let currency = get_s(self, "_currency");
        let min_f = self
            .ctx
            .atoms
            .lookup_str("_minFrac")
            .and_then(|a| self.ctx.heap.get_property(oh, a).ok())
            .and_then(Value::as_int32)
            .unwrap_or(0) as usize;
        let max_f = self
            .ctx
            .atoms
            .lookup_str("_maxFrac")
            .and_then(|a| self.ctx.heap.get_property(oh, a).ok())
            .and_then(Value::as_int32)
            .unwrap_or(3) as usize;
        let grp = self
            .ctx
            .atoms
            .lookup_str("_grouping")
            .and_then(|a| self.ctx.heap.get_property(oh, a).ok())
            .is_none_or(|v| ops::to_boolean(&self.ctx.heap, v));
        let n = ops::to_number(&self.ctx.heap, arg0);
        let out = negu_builtins::intl::format_number_locale(
            n, &loc, &style, &currency, min_f, max_f, grp,
        );
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&out, &roots!(self))?,
        ))
    }

    #[cfg(feature = "intl")]
    fn intl_collator_ctor(&mut self, loc_v: Value, opts_v: Value) -> Result<Value, VmError> {
        let loc = if loc_v.is_undefined() {
            String::from("en-US")
        } else {
            negu_builtins::intl::canonicalize_locale(&ops::to_string_lossy(&self.ctx.heap, loc_v))
                .unwrap_or_else(|_| String::from("en-US"))
        };
        let mut sens = String::from("variant");
        if let Some(opts) = opts_v.as_object() {
            let a = self.ctx.atoms.intern_str("sensitivity");
            let v = self.ctx.heap.get_property(opts, a)?;
            if !v.is_undefined() {
                sens = ops::to_string_lossy(&self.ctx.heap, v);
            }
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let obj = self.ctx.heap.alloc_ordinary(
                Some(self.ctx.intrinsics.modern()?.intl_collator_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(obj));
            let a_loc = self.ctx.atoms.intern_str("_locale");
            let a_sens = self.ctx.atoms.intern_str("_sensitivity");
            let lh = self.ctx.heap.alloc_str(&loc, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(lh));
            let sh = self.ctx.heap.alloc_str(&sens, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(sh));
            self.ctx
                .heap
                .set_property(obj, a_loc, Value::from_string(lh), &roots!(self))?;
            self.ctx
                .heap
                .set_property(obj, a_sens, Value::from_string(sh), &roots!(self))?;
            Ok(Value::from_object(obj))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[cfg(feature = "intl")]
    fn intl_collator_compare(
        &mut self,
        this_val: Value,
        a: Value,
        b: Value,
    ) -> Result<Value, VmError> {
        let sens = this_val
            .as_object()
            .and_then(|oh| {
                self.ctx
                    .atoms
                    .lookup_str("_sensitivity")
                    .and_then(|at| self.ctx.heap.get_property(oh, at).ok())
            })
            .map(|v| ops::to_string_lossy(&self.ctx.heap, v))
            .unwrap_or_else(|| String::from("variant"));
        let sa = ops::to_string_lossy(&self.ctx.heap, a);
        let sb = ops::to_string_lossy(&self.ctx.heap, b);
        Ok(Value::from_int32(negu_builtins::intl::collate(
            &sa, &sb, &sens,
        )))
    }

    #[cfg(feature = "intl")]
    fn intl_pr_ctor(&mut self, loc_v: Value, opts_v: Value) -> Result<Value, VmError> {
        let loc = if loc_v.is_undefined() {
            String::from("en-US")
        } else {
            negu_builtins::intl::canonicalize_locale(&ops::to_string_lossy(&self.ctx.heap, loc_v))
                .unwrap_or_else(|_| String::from("en-US"))
        };
        let mut ty = String::from("cardinal");
        if let Some(opts) = opts_v.as_object() {
            let a = self.ctx.atoms.intern_str("type");
            let v = self.ctx.heap.get_property(opts, a)?;
            if !v.is_undefined() {
                ty = ops::to_string_lossy(&self.ctx.heap, v);
            }
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let obj = self.ctx.heap.alloc_ordinary(
                Some(self.ctx.intrinsics.modern()?.intl_plural_rules_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(obj));
            let a_loc = self.ctx.atoms.intern_str("_locale");
            let a_ty = self.ctx.atoms.intern_str("_type");
            let lh = self.ctx.heap.alloc_str(&loc, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(lh));
            let th = self.ctx.heap.alloc_str(&ty, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(th));
            self.ctx
                .heap
                .set_property(obj, a_loc, Value::from_string(lh), &roots!(self))?;
            self.ctx
                .heap
                .set_property(obj, a_ty, Value::from_string(th), &roots!(self))?;
            Ok(Value::from_object(obj))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[cfg(feature = "intl")]
    fn intl_pr_select(&mut self, this_val: Value, arg0: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let loc = self
            .ctx
            .atoms
            .lookup_str("_locale")
            .and_then(|a| self.ctx.heap.get_property(oh, a).ok())
            .map(|v| ops::to_string_lossy(&self.ctx.heap, v))
            .unwrap_or_else(|| String::from("en-US"));
        let ordinal = self
            .ctx
            .atoms
            .lookup_str("_type")
            .and_then(|a| self.ctx.heap.get_property(oh, a).ok())
            .is_some_and(|v| ops::to_string_lossy(&self.ctx.heap, v) == "ordinal");
        let n = ops::to_number(&self.ctx.heap, arg0);
        let cat = negu_builtins::intl::plural_select(n, &loc, ordinal);
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(cat, &roots!(self))?,
        ))
    }

    #[cfg(feature = "intl")]
    fn intl_resolved_options(&mut self, this_val: Value) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let out = self
                .ctx
                .heap
                .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(out));
            if let Some(oh) = this_val.as_object()
                && let Some(a) = self.ctx.atoms.lookup_str("_locale")
            {
                let v = self.ctx.heap.get_property(oh, a)?;
                let a_loc = self.ctx.atoms.intern_str("locale");
                self.ctx.heap.set_property(out, a_loc, v, &roots!(self))?;
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
}
