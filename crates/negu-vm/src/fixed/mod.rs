//! Fachada `FixedNano` sin `unsafe` ni asignaciones globales (`C1`, `C2`, `D4`).
//!
//! Opera exclusivamente dentro de un `&'buf mut [u8]` propiedad del host.
//! En C2 acepta `&VerifiedModule`; en D4 añade verificación directa de bytes
//! crudos `.nbc` usando la región scratch dentro del mismo búfer.

pub mod arena;
pub mod builtins;
pub mod vm;

use core::sync::atomic::{AtomicU64, Ordering};

use negu_bytecode::{VerifiedModule, VerifyError, verify_borrowed};
use negu_runtime::Value;

pub use arena::{FixedError, FixedInterruptFlag, FixedMemoryReport, FixedNanoConfig, FixedProgram};
pub use vm::{FixedCallView, FixedHostHandler};

use arena::{Arena, NONE_U32};
use builtins::bootstrap_nano;
use vm::{
    FixedVm, InstalledSource, NoHostHandler, format_value_into_arena, install_borrowed_into,
    install_verified_into, uninstall_from,
};

fn map_verify_err(e: VerifyError) -> FixedError {
    match e {
        VerifyError::ScratchExhausted => FixedError::ScratchExhausted,
        other => FixedError::Verify(other),
    }
}

const MAX_SUPPORTED_MODULES: usize = 32;
static NEXT_FIXED_ID: AtomicU64 = AtomicU64::new(1);

/// Instancia T0 de Nano respaldada al 100 % por un búfer `&'buf mut [u8]` del host.
pub struct FixedNano<'buf, 'img> {
    arena: Arena<'buf>,
    sources: [InstalledSource<'img>; MAX_SUPPORTED_MODULES],
    instance_id: u64,
    interrupt: FixedInterruptFlag<'buf>,
    rng: Option<fn() -> f64>,
}

impl<'buf, 'img> FixedNano<'buf, 'img> {
    /// Inicializa un `FixedNano` dentro de `buffer` con particiones automáticas
    /// ajustadas a su tamaño (admite desde 32 KiB hasta varios MiB).
    pub fn new(buffer: &'buf mut [u8], instruction_budget: usize) -> Result<Self, FixedError> {
        let cfg = FixedNanoConfig::for_buffer_bytes(buffer.len(), instruction_budget);
        Self::with_config(buffer, cfg, FixedInterruptFlag::none())
    }

    pub fn with_config(
        buffer: &'buf mut [u8],
        mut cfg: FixedNanoConfig,
        interrupt: FixedInterruptFlag<'buf>,
    ) -> Result<Self, FixedError> {
        if cfg.max_modules > MAX_SUPPORTED_MODULES {
            cfg.max_modules = MAX_SUPPORTED_MODULES;
        }
        let mut arena = Arena::init(buffer, cfg)?;
        bootstrap_nano(&mut arena)?;
        Ok(Self {
            arena,
            sources: [InstalledSource::None; MAX_SUPPORTED_MODULES],
            instance_id: NEXT_FIXED_ID.fetch_add(1, Ordering::Relaxed),
            interrupt,
            rng: None,
        })
    }

    pub fn set_random(&mut self, rng: Option<fn() -> f64>) {
        self.rng = rng;
    }

    pub fn set_interrupt(&mut self, flag: FixedInterruptFlag<'buf>) {
        self.interrupt = flag;
    }

    /// Inyecta un fallo determinista `OutOfMemory` en la reserva número `n`
    /// (útil para auditoría por punto de reserva en C2/C4).
    pub fn set_fail_after_allocs(&mut self, limit: Option<u32>) {
        self.arena.fail_after_allocs = limit;
        self.arena.alloc_count = 0;
    }

    pub fn alloc_count(&self) -> u32 {
        self.arena.alloc_count
    }

    /// Registra un identificador global para una función atendida por `FixedHostHandler`.
    pub fn register_host_fn(
        &mut self,
        name: &str,
        arity: u8,
        host_id: u16,
    ) -> Result<(), FixedError> {
        if self.arena.host_fn_count >= self.arena.cfg.max_host_fns {
            return Err(FixedError::OutOfMemory);
        }
        let atom = self.arena.intern_str(name)?;
        let idx = self.arena.host_fn_count;
        let off = self.arena.host_fn_off(idx);
        arena::wr_u32(self.arena.buf, off, atom.0);
        arena::wr_u16(self.arena.buf, off + 4, host_id);
        self.arena.buf[off + 6] = arity;
        self.arena.buf[off + 7] = 1;
        self.arena.host_fn_count += 1;
        Ok(())
    }

    /// Verifica bytes crudos `.nbc` dentro de la Región 3 scratch (0 `alloc`) e
    /// instala el programa de forma atómica sin copiar su sección `CODE`.
    pub fn install_nbc(&mut self, raw: &'img [u8]) -> Result<FixedProgram, FixedError> {
        let v_off = self.arena.layout.verify_off;
        let v_len = self.arena.layout.verify_len;
        let module = verify_borrowed(raw, &mut self.arena.buf[v_off..v_off + v_len])
            .map_err(map_verify_err)?;
        install_borrowed_into(&mut self.arena, &mut self.sources, self.instance_id, module)
    }

    /// Verifica, instala temporalmente, ejecuta y desinstala una imagen `.nbc`
    /// de vida corta (`0 alloc`, sin retener referencia al terminar).
    pub fn run_nbc(
        &mut self,
        raw: &[u8],
        host: Option<&mut dyn FixedHostHandler>,
    ) -> Result<Value, FixedError> {
        let v_off = self.arena.layout.verify_off;
        let v_len = self.arena.layout.verify_len;
        let module = verify_borrowed(raw, &mut self.arena.buf[v_off..v_off + v_len])
            .map_err(map_verify_err)?;
        let mut local_sources: [InstalledSource<'_>; MAX_SUPPORTED_MODULES] = self.sources;
        let prog = install_borrowed_into(
            &mut self.arena,
            &mut local_sources,
            self.instance_id,
            module,
        )?;
        let res = {
            let mut no_host = NoHostHandler;
            let handler: &mut dyn FixedHostHandler = match host {
                Some(h) => h,
                None => &mut no_host,
            };
            let mut vm = FixedVm {
                budget: self.arena.cfg.instruction_budget,
                arena: &mut self.arena,
                sources: &local_sources,
                interrupt: self.interrupt,
                rng: self.rng,
                instance_id: self.instance_id,
                host: handler,
            };
            vm.run_program(prog)
        };
        let _ = uninstall_from(&mut self.arena, &mut local_sources, self.instance_id, prog);
        res
    }

    pub fn instruction_budget(&self) -> usize {
        self.arena.cfg.instruction_budget
    }

    pub fn max_modules(&self) -> usize {
        self.arena.cfg.max_modules
    }

    pub fn has_random(&self) -> bool {
        self.rng.is_some()
    }

    pub fn total_buffer_bytes(&self) -> usize {
        self.arena.layout.total_bytes
    }

    /// Instala un `VerifiedModule` de forma atómica sin copiar su sección `CODE`.
    pub fn install_verified(
        &mut self,
        module: &'img VerifiedModule,
    ) -> Result<FixedProgram, FixedError> {
        install_verified_into(&mut self.arena, &mut self.sources, self.instance_id, module)
    }

    /// Desinstala un programa previamente instalado e invalida su identificador.
    pub fn uninstall(&mut self, prog: FixedProgram) -> Result<(), FixedError> {
        uninstall_from(&mut self.arena, &mut self.sources, self.instance_id, prog)
    }

    pub fn invoke(&mut self, prog: FixedProgram) -> Result<Value, FixedError> {
        let mut none = NoHostHandler;
        self.invoke_with_host(prog, &mut none)
    }

    pub fn invoke_with_host(
        &mut self,
        prog: FixedProgram,
        host: &mut dyn FixedHostHandler,
    ) -> Result<Value, FixedError> {
        let mut vm = FixedVm {
            budget: self.arena.cfg.instruction_budget,
            arena: &mut self.arena,
            sources: &self.sources,
            interrupt: self.interrupt,
            rng: self.rng,
            instance_id: self.instance_id,
            host,
        };
        vm.run_program(prog)
    }

    pub fn collect_garbage(&mut self) -> usize {
        self.arena.collect_and_compact()
    }

    pub fn format_value_into(&self, value: Value, out: &mut [u8]) -> usize {
        format_value_into_arena(&self.arena, value, out)
    }

    /// Escribe la última excepción no capturada (si existe) al escritor del host.
    pub fn write_last_error(&self, w: &mut dyn core::fmt::Write) -> core::fmt::Result {
        w.write_str(self.arena.error_message())
    }

    pub fn last_error_message(&self) -> &str {
        self.arena.error_message()
    }

    pub fn memory_report(&self) -> FixedMemoryReport {
        self.arena.report()
    }

    pub fn installed_count(&self) -> usize {
        self.arena.installed_count
    }

    /// Devuelve el offset del slot de módulo (diagnóstico interno de pruebas).
    pub fn has_program(&self, prog: FixedProgram) -> bool {
        if prog.instance_id != self.instance_id
            || (prog.slot as usize) >= self.arena.cfg.max_modules
        {
            return false;
        }
        let m_off = self.arena.module_off(prog.slot as usize);
        self.arena.buf[m_off] != 0
            && arena::rd_u32(self.arena.buf, m_off + 4) == prog.generation
            && arena::rd_u32(self.arena.buf, m_off + 8) != NONE_U32
            || (self.arena.buf[m_off] != 0
                && arena::rd_u32(self.arena.buf, m_off + 4) == prog.generation)
    }
}
