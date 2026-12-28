//! Backend piloto T2 aislado para Negu Engine (`ADR-0080`, `ADR-0081`).
//!
//! El único módulo con `#![allow(unsafe_code)]` es `wx_mem`. El resto del
//! crate y `negu-jit-mir` prohíben `unsafe`.

pub mod abi;
pub mod baseline_x64;
pub mod config;
#[cfg(feature = "cranelift-bench")]
pub mod cranelift_bench;
pub mod wx_mem;

use core::sync::atomic::AtomicBool;
use std::time::Instant;

use negu_bytecode::VerifiedModule;
use negu_jit_mir::{JitEligibility, lower_function};
use negu_runtime::Value;

pub use abi::{
    CompiledBuffer, EXIT_DEOPT, EXIT_INTERRUPT, EXIT_RETURN, JitBackendKind, JitExecState,
    PcMapEntry, SafepointDesc,
};
pub use config::{JitConfig, JitError, JitStats};
pub use negu_jit_mir::{
    IneligibleReason, JitLimits, JitMirFunction, ModuleEligibilityReport,
    analyze_module_eligibility,
};
use wx_mem::ExecutableCode;

/// Identificador opaco de una función publicada dentro de un `JitEngine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompiledFnId(usize);

/// Resultado devuelto por la invocación nativa de una función T2.
#[derive(Clone, Copy, Debug)]
pub enum JitOutcome {
    Return(Value),
    Deopt { pc: u32 },
    Interrupt { pc: u32 },
}

struct CompiledEntry {
    exec: ExecutableCode,
    frame_size: usize,
    pc_map: Vec<PcMapEntry>,
    safepoints: Vec<SafepointDesc>,
    backend: JitBackendKind,
    metadata_bytes: usize,
}

/// Motor experimental T2 aislado, con activación explícita y presupuestos por
/// instancia (`ADR-0080`). No se conecta a `negu-vm` hasta la etapa `O`.
pub struct JitEngine {
    config: JitConfig,
    stats: JitStats,
    entries: Vec<Option<CompiledEntry>>,
}

impl JitEngine {
    pub fn new(config: JitConfig) -> Self {
        Self {
            config,
            stats: JitStats::default(),
            entries: Vec::new(),
        }
    }

    pub fn config(&self) -> &JitConfig {
        &self.config
    }

    pub fn stats(&self) -> &JitStats {
        &self.stats
    }

    pub fn compiled_backend(&self, id: CompiledFnId) -> Option<JitBackendKind> {
        self.entries.get(id.0)?.as_ref().map(|e| e.backend)
    }

    pub fn compiled_code_len(&self, id: CompiledFnId) -> Option<usize> {
        self.entries.get(id.0)?.as_ref().map(|e| e.exec.code_len())
    }

    pub fn compiled_mapped_len(&self, id: CompiledFnId) -> Option<usize> {
        self.entries
            .get(id.0)?
            .as_ref()
            .map(|e| e.exec.mapped_len())
    }

    pub fn pc_map(&self, id: CompiledFnId) -> Option<&[PcMapEntry]> {
        self.entries
            .get(id.0)?
            .as_ref()
            .map(|e| e.pc_map.as_slice())
    }

    pub fn safepoints(&self, id: CompiledFnId) -> Option<&[SafepointDesc]> {
        self.entries
            .get(id.0)?
            .as_ref()
            .map(|e| e.safepoints.as_slice())
    }

    fn publish_buffer(
        &mut self,
        buf: CompiledBuffer,
        frame_size: usize,
        compile_ns: u64,
    ) -> Result<CompiledFnId, JitError> {
        let meta_bytes = buf.metadata_bytes();
        let next_meta = self
            .stats
            .metadata_bytes_used
            .checked_add(meta_bytes)
            .ok_or(JitError::MetadataBudgetExceeded)?;
        if next_meta > self.config.max_metadata_bytes {
            return Err(JitError::MetadataBudgetExceeded);
        }

        let ps = wx_mem::page_size();
        let projected_mapped = buf
            .code
            .len()
            .checked_add(ps - 1)
            .map(|n| n & !(ps - 1))
            .ok_or(JitError::CodeBudgetExceeded)?;
        let next_code = self
            .stats
            .code_bytes_used
            .checked_add(projected_mapped)
            .ok_or(JitError::CodeBudgetExceeded)?;
        if next_code > self.config.max_code_bytes {
            return Err(JitError::CodeBudgetExceeded);
        }

        let exec = ExecutableCode::publish(&buf.code)?;
        let mapped_len = exec.mapped_len();
        self.stats.compiled_fns += 1;
        self.stats.code_bytes_used += mapped_len;
        self.stats.metadata_bytes_used += meta_bytes;
        self.stats.compile_time_ns = self.stats.compile_time_ns.saturating_add(compile_ns);

        let id = CompiledFnId(self.entries.len());
        self.entries.push(Some(CompiledEntry {
            exec,
            frame_size,
            pc_map: buf.pc_map,
            safepoints: buf.safepoints,
            backend: buf.backend,
            metadata_bytes: meta_bytes,
        }));
        Ok(id)
    }

    fn prepare_fn(
        &mut self,
        module: &VerifiedModule,
        fn_idx: u32,
    ) -> Result<JitMirFunction, JitError> {
        if !self.config.enabled {
            return Err(JitError::Disabled);
        }
        if self.stats.compiled_fns >= self.config.max_compiled_functions {
            return Err(JitError::FunctionLimitExceeded);
        }
        let mir = lower_function(module, fn_idx, self.config.limits());
        if let JitEligibility::Ineligible(reason) = mir.eligibility {
            self.stats.ineligible_fns += 1;
            return Err(JitError::Ineligible(reason));
        }
        Ok(mir)
    }

    /// Compila una sola función mediante el emisor `baseline-x64`.
    pub fn compile_function(
        &mut self,
        module: &VerifiedModule,
        fn_idx: u32,
    ) -> Result<CompiledFnId, JitError> {
        let t0 = Instant::now();
        let mir = self.prepare_fn(module, fn_idx)?;
        let buf = baseline_x64::compile_baseline_x64(&mir)?;
        let frame_size = mir.frame_size as usize;
        let compile_ns = t0.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        self.publish_buffer(buf, frame_size, compile_ns)
    }

    /// Compila una sola función mediante Cranelift en proceso (`M2`).
    #[cfg(feature = "cranelift-bench")]
    pub fn compile_function_cranelift(
        &mut self,
        module: &VerifiedModule,
        fn_idx: u32,
        opt_level: &str,
    ) -> Result<CompiledFnId, JitError> {
        let t0 = Instant::now();
        let mir = self.prepare_fn(module, fn_idx)?;
        let buf = cranelift_bench::compile_cranelift_inproc(&mir, opt_level)?;
        let frame_size = mir.frame_size as usize;
        let compile_ns = t0.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        self.publish_buffer(buf, frame_size, compile_ns)
    }

    /// Invoca directamente una función T2 compilada sobre `regs`, `acc` y `budget`.
    pub fn execute(
        &mut self,
        id: CompiledFnId,
        regs: &mut [u64],
        acc: &mut u64,
        budget: &mut u64,
        interrupt: Option<&AtomicBool>,
    ) -> Result<JitOutcome, JitError> {
        let entry = self
            .entries
            .get(id.0)
            .and_then(Option::as_ref)
            .ok_or(JitError::InvalidFunctionId)?;
        if regs.len() < entry.frame_size {
            return Err(JitError::RegsTooSmall {
                expected: entry.frame_size,
                actual: regs.len(),
            });
        }
        let mut state = JitExecState {
            regs: regs.as_mut_ptr(),
            regs_len: regs.len() as u32,
            _pad0: 0,
            acc: *acc,
            budget: *budget,
            interrupt_ptr: interrupt.map_or(core::ptr::null(), |a| a as *const AtomicBool),
            exit_reason: EXIT_RETURN,
            exit_pc: 0,
        };
        self.stats.native_entries += 1;
        let rc = entry.exec.call(&mut state);
        *acc = state.acc;
        *budget = state.budget;
        match rc {
            EXIT_RETURN => Ok(JitOutcome::Return(Value::from_raw_bits_internal(state.acc))),
            EXIT_DEOPT => {
                self.stats.deopt_exits += 1;
                Ok(JitOutcome::Deopt { pc: state.exit_pc })
            }
            EXIT_INTERRUPT => {
                self.stats.interrupt_exits += 1;
                Ok(JitOutcome::Interrupt { pc: state.exit_pc })
            }
            other => Err(JitError::EmitError(format!(
                "código de salida T2 inesperado: {other}"
            ))),
        }
    }

    /// Retira y libera todas las páginas ejecutables y metadatos retenidos.
    pub fn retire_all(&mut self) {
        for slot in &mut self.entries {
            if let Some(entry) = slot.take() {
                self.stats.compiled_fns = self.stats.compiled_fns.saturating_sub(1);
                self.stats.code_bytes_used = self
                    .stats
                    .code_bytes_used
                    .saturating_sub(entry.exec.mapped_len());
                self.stats.metadata_bytes_used = self
                    .stats
                    .metadata_bytes_used
                    .saturating_sub(entry.metadata_bytes);
            }
        }
        self.entries.clear();
    }
}

impl Drop for JitEngine {
    fn drop(&mut self) {
        self.retire_all();
    }
}
