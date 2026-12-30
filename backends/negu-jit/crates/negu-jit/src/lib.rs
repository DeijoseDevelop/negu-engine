//! Backend piloto T2 aislado para Negu Engine (`ADR-0080`, `ADR-0081`).
//!
//! El único módulo con `#![allow(unsafe_code)]` es `wx_mem`. El resto del
//! crate y `negu-jit-mir` prohíben `unsafe`.

pub mod abi;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    target_arch = "x86_64",
    target_pointer_width = "64"
))]
pub mod baseline_x64;
pub mod config;
#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_pointer_width = "64"
))]
#[cfg(feature = "cranelift-bench")]
pub mod cranelift_bench;
mod wx_mem;

#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    target_arch = "aarch64",
    target_endian = "little",
    target_pointer_width = "64"
))]
mod baseline_aarch64;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    target_arch = "aarch64",
    target_endian = "little",
    target_pointer_width = "64"
))]
use baseline_aarch64 as baseline;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    target_arch = "x86_64",
    target_pointer_width = "64"
))]
use baseline_x64 as baseline;
use core::sync::atomic::AtomicBool;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
use std::time::Instant;

use negu_bytecode::VerifiedModule;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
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
pub struct CompiledFnId {
    slot: usize,
    serial: usize,
}

#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
fn next_serial() -> Result<usize, JitError> {
    use core::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
        .map_err(|_| JitError::FunctionLimitExceeded)
}

/// Resultado devuelto por la invocación nativa de una función T2.
#[derive(Clone, Copy, Debug)]
pub enum JitOutcome {
    Return(Value),
    Deopt { pc: u32 },
    Interrupt { pc: u32 },
}

struct CompiledEntry {
    serial: usize,
    exec: ExecutableCode,
    frame_size: usize,
    pc_map: Vec<PcMapEntry>,
    safepoints: Vec<SafepointDesc>,
    backend: JitBackendKind,
}

/// Motor experimental T2 aislado, con activación explícita y presupuestos por
/// instancia (`ADR-0080`). No se conecta a `negu-vm` hasta la etapa `O`.
pub struct JitEngine {
    config: JitConfig,
    stats: JitStats,
    entries: Vec<Option<CompiledEntry>>,
    blocked: Option<JitError>,
}

impl JitEngine {
    pub fn new(config: JitConfig) -> Self {
        Self {
            config,
            stats: JitStats::default(),
            entries: Vec::new(),
            blocked: None,
        }
    }

    pub fn config(&self) -> &JitConfig {
        &self.config
    }

    pub fn stats(&self) -> &JitStats {
        &self.stats
    }

    fn entry(&self, id: CompiledFnId) -> Option<&CompiledEntry> {
        self.entries
            .get(id.slot)
            .and_then(Option::as_ref)
            .filter(|entry| entry.serial == id.serial)
    }

    /// Comprueba que el piloto realmente entró en código nativo.
    pub fn require_native_entry(&self) -> Result<(), JitError> {
        if self.stats.native_entries > 0 {
            Ok(())
        } else if !self.config.enabled {
            Err(JitError::Disabled)
        } else {
            Err(self.blocked.clone().unwrap_or(JitError::NeverEntered))
        }
    }

    pub fn compiled_backend(&self, id: CompiledFnId) -> Option<JitBackendKind> {
        Some(self.entry(id)?.backend)
    }
    pub fn compiled_code_len(&self, id: CompiledFnId) -> Option<usize> {
        Some(self.entry(id)?.exec.code_len())
    }
    pub fn compiled_mapped_len(&self, id: CompiledFnId) -> Option<usize> {
        Some(self.entry(id)?.exec.mapped_len())
    }
    pub fn pc_map(&self, id: CompiledFnId) -> Option<&[PcMapEntry]> {
        Some(&self.entry(id)?.pc_map)
    }
    pub fn safepoints(&self, id: CompiledFnId) -> Option<&[SafepointDesc]> {
        Some(&self.entry(id)?.safepoints)
    }

    #[cfg(all(
        any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
        any(
            target_arch = "x86_64",
            all(target_arch = "aarch64", target_endian = "little")
        ),
        target_pointer_width = "64"
    ))]
    fn publish_buffer(
        &mut self,
        buf: CompiledBuffer,
        frame_size: usize,
        compile_ns: u64,
    ) -> Result<CompiledFnId, JitError> {
        let vacant = self.entries.iter().position(Option::is_none);
        let meta_bytes = buf.metadata_bytes().saturating_add(if vacant.is_some() {
            0
        } else {
            size_of::<Option<CompiledEntry>>()
        });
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

        let serial = next_serial()?;
        let exec = ExecutableCode::publish(&buf.code)?;
        if vacant.is_none() {
            self.entries
                .try_reserve_exact(1)
                .map_err(|_| JitError::MemoryAllocFailed)?;
        }
        let mapped_len = exec.mapped_len();
        self.stats.compiled_fns += 1;
        self.stats.code_bytes_used += mapped_len;
        self.stats.metadata_bytes_used += meta_bytes;
        self.stats.compile_time_ns = self.stats.compile_time_ns.saturating_add(compile_ns);

        let id = CompiledFnId {
            slot: vacant.unwrap_or(self.entries.len()),
            serial,
        };
        let entry = Some(CompiledEntry {
            serial,
            exec,
            frame_size,
            pc_map: buf.pc_map,
            safepoints: buf.safepoints,
            backend: buf.backend,
        });
        if let Some(index) = vacant {
            self.entries[index] = entry;
        } else {
            self.entries.push(entry);
        }
        Ok(id)
    }

    #[cfg(all(
        any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
        any(
            target_arch = "x86_64",
            all(target_arch = "aarch64", target_endian = "little")
        ),
        target_pointer_width = "64"
    ))]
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
        if let Some(error) = &self.blocked {
            return Err(error.clone());
        }
        let mir = lower_function(module, fn_idx, self.config.limits());
        if let JitEligibility::Ineligible(reason) = mir.eligibility {
            if reason == IneligibleReason::MemoryAllocFailed {
                return Err(JitError::MemoryAllocFailed);
            }
            self.stats.ineligible_fns += 1;
            return Err(JitError::Ineligible(reason));
        }
        Ok(mir)
    }

    /// Selecciona el intérprete del host solo si la compilación falla antes
    /// de entrar. El host recibe el motivo incluso si el fallback tiene éxito.
    pub fn compile_or_fallback<T>(
        &mut self,
        module: &VerifiedModule,
        fn_idx: u32,
        native: impl FnOnce(&mut Self, CompiledFnId) -> T,
        interpreter: impl FnOnce(JitError) -> T,
    ) -> T {
        match self.compile_function(module, fn_idx) {
            Ok(id) => native(self, id),
            Err(reason) => interpreter(reason),
        }
    }

    /// Compila una sola función mediante el emisor baseline nativo.
    pub fn compile_function(
        &mut self,
        module: &VerifiedModule,
        fn_idx: u32,
    ) -> Result<CompiledFnId, JitError> {
        if !self.config.enabled {
            return Err(JitError::Disabled);
        }
        #[cfg(not(all(
            any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
            any(
                target_arch = "x86_64",
                all(target_arch = "aarch64", target_endian = "little")
            ),
            target_pointer_width = "64"
        )))]
        {
            let _ = (module, fn_idx);
            self.blocked = Some(JitError::UnsupportedPlatform);
            Err(JitError::UnsupportedPlatform)
        }
        #[cfg(all(
            any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
            any(
                target_arch = "x86_64",
                all(target_arch = "aarch64", target_endian = "little")
            ),
            target_pointer_width = "64"
        ))]
        {
            if let Some(error) = &self.blocked {
                return Err(error.clone());
            }
            let result = self.compile_baseline(module, fn_idx);
            if let Err(
                error @ (JitError::MemoryAllocFailed
                | JitError::MemoryProtectFailed
                | JitError::CodeBudgetExceeded
                | JitError::MetadataBudgetExceeded
                | JitError::ScratchBudgetExceeded),
            ) = &result
            {
                self.blocked = Some(error.clone());
            }
            result
        }
    }

    #[cfg(all(
        any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
        any(
            target_arch = "x86_64",
            all(target_arch = "aarch64", target_endian = "little")
        ),
        target_pointer_width = "64"
    ))]
    fn compile_baseline(
        &mut self,
        module: &VerifiedModule,
        fn_idx: u32,
    ) -> Result<CompiledFnId, JitError> {
        let t0 = Instant::now();
        let len = module
            .functions()
            .get(fn_idx as usize)
            .map_or(0, |fd| fd.code_len);
        if len <= self.config.max_fn_bytecode_bytes {
            // Reserva conservadora por byte de entrada para MIR, parches y emisión.
            let scratch = baseline::scratch_bound(len as usize);
            if scratch > self.config.max_scratch_bytes {
                return Err(JitError::ScratchBudgetExceeded);
            }
            self.stats.peak_scratch_estimate = self.stats.peak_scratch_estimate.max(scratch);
        }
        self.stats.compile_attempts += 1;
        let mir = self.prepare_fn(module, fn_idx)?;
        let buf = baseline::compile(&mir)?;
        let frame_size = mir.frame_size as usize;
        drop(mir);
        let compile_ns = t0.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        self.publish_buffer(buf, frame_size, compile_ns)
    }

    /// Compila una sola función mediante Cranelift en proceso (`M2`).
    #[cfg(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_pointer_width = "64"
    ))]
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
            .get(id.slot)
            .and_then(Option::as_ref)
            .filter(|e| e.serial == id.serial)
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

    /// Retira solo esta generación después de volver del código nativo.
    /// Mientras queden entradas vivas, los huecos siguen consumiendo presupuesto.
    pub fn retire(&mut self, id: CompiledFnId) -> Result<(), JitError> {
        let entry = self.entry(id).ok_or(JitError::InvalidFunctionId)?;
        let mapped = entry.exec.mapped_len();
        let payload = entry.pc_map.capacity() * size_of::<PcMapEntry>()
            + entry.safepoints.capacity() * size_of::<SafepointDesc>();
        if self.stats.compiled_fns == 1 {
            self.retire_all();
        } else {
            self.entries[id.slot] = None;
            self.stats.compiled_fns -= 1;
            self.stats.code_bytes_used -= mapped;
            self.stats.metadata_bytes_used -= payload;
            if matches!(
                self.blocked,
                Some(JitError::CodeBudgetExceeded | JitError::MetadataBudgetExceeded)
            ) {
                self.blocked = None;
            }
        }
        Ok(())
    }

    /// Retira y libera todas las páginas ejecutables y metadatos retenidos.
    pub fn retire_all(&mut self) {
        // El préstamo exclusivo impide retirar mientras execute mantiene un marco.
        drop(core::mem::take(&mut self.entries));
        self.stats.compiled_fns = 0;
        self.stats.code_bytes_used = 0;
        self.stats.metadata_bytes_used = 0;
        self.blocked = None;
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
mod safepoints;
