//! Único módulo con `#![allow(unsafe_code)]` en `backends/negu-jit/`.
//!
//! Reserva páginas anónimas con `PROT_READ | PROT_WRITE`, escribe el código
//! verificado y cambia los permisos a `PROT_READ | PROT_EXEC` (`W^X` estricto:
//! jamás `RWX` simultáneo). Cero dependencias externas (`libc`).

#![allow(unsafe_code)]

use crate::abi::JitExecState;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
use crate::config::JitError;

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
mod imp {
    use super::*;
    use core::ptr;

    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const PROT_EXEC: i32 = 4;
    const MAP_PRIVATE: i32 = 0x02;
    const MAP_ANONYMOUS: i32 = 0x20;
    const _SC_PAGESIZE: i32 = 30;
    const MAP_FAILED: *mut u8 = usize::MAX as *mut u8;

    unsafe extern "C" {
        fn personality(persona: core::ffi::c_ulong) -> i32;
        fn mmap(
            addr: *mut u8,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: isize,
        ) -> *mut u8;
        fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
        fn munmap(addr: *mut u8, len: usize) -> i32;
        fn sysconf(name: i32) -> isize;
    }

    pub fn page_size() -> usize {
        // SAFETY: `sysconf(_SC_PAGESIZE)` no lee ni escribe memoria de usuario.
        let ps = unsafe { sysconf(_SC_PAGESIZE) };
        if ps > 0 && (ps as usize).is_power_of_two() {
            ps as usize
        } else {
            4096
        }
    }

    pub struct ExecutableCode {
        ptr: *mut u8,
        mapped_len: usize,
        code_len: usize,
    }

    impl ExecutableCode {
        pub fn publish(code: &[u8]) -> Result<Self, JitError> {
            if code.is_empty() {
                return Err(JitError::EmitError(String::from("búfer de código vacío")));
            }
            // SAFETY: consulta sin modificar la personalidad del hilo. Con
            // READ_IMPLIES_EXEC incluso el mmap inicial RW podría ser ejecutable.
            let flags = unsafe { personality(0xffff_ffff) };
            if flags < 0 || flags & 0x0040_0000 != 0 {
                return Err(JitError::MemoryProtectFailed);
            }
            let ps = page_size();
            let mapped_len = code
                .len()
                .checked_add(ps - 1)
                .map(|n| n & !(ps - 1))
                .ok_or(JitError::MemoryAllocFailed)?;

            // SAFETY: Solicita memoria anónima privada RW (nunca RWX) con
            // longitud alineada al tamaño de página del sistema.
            let ptr = unsafe {
                mmap(
                    ptr::null_mut(),
                    mapped_len,
                    PROT_READ | PROT_WRITE,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if ptr == MAP_FAILED {
                return Err(JitError::MemoryAllocFailed);
            }

            // Desde aquí cualquier error parcial libera también la reserva RW.
            let owner = Self {
                ptr,
                mapped_len,
                code_len: code.len(),
            };
            if ptr.is_null() {
                return Err(JitError::MemoryAllocFailed);
            }
            #[cfg(test)]
            observe_mapping(ptr, "rw-p")?;

            // SAFETY: `ptr` apunta a `mapped_len` bytes recién mapeados como RW
            // y exclusivos de este propietario; `code.len() <= mapped_len`.
            unsafe {
                // ARM64 conserva el relleno anónimo a cero (UDF).
                #[cfg(target_arch = "x86_64")]
                ptr::write_bytes(ptr, 0xCC, mapped_len);
                ptr::copy_nonoverlapping(code.as_ptr(), ptr, code.len());
            }

            // SAFETY: Se retira `PROT_WRITE` y se concede `PROT_EXEC` tras
            // concluir toda escritura; en x86-64 la coherencia I-cache es
            // garantizada por hardware.
            let rc = unsafe { mprotect(ptr, mapped_len, PROT_READ | PROT_EXEC) };
            if rc != 0 {
                return Err(JitError::MemoryProtectFailed);
            }
            #[cfg(target_arch = "aarch64")]
            owner.sync_instructions();
            #[cfg(test)]
            observe_mapping(ptr, "r-xp")?;
            Ok(owner)
        }

        #[cfg(target_arch = "aarch64")]
        fn sync_instructions(&self) {
            use core::arch::asm;
            let ctr: u64;
            // SAFETY: solo leemos CTR_EL0. El mapeo propio sigue vivo y RX.
            unsafe {
                asm!("mrs {}, ctr_el0", out(reg) ctr, options(nostack, preserves_flags));
            }
            let start = self.ptr.addr();
            let end = start + self.code_len;
            let lines = |shift: u32| {
                let bytes = 4usize << ((ctr >> shift) & 15);
                (start & !(bytes - 1)..end).step_by(bytes)
            };
            // SAFETY: las operaciones afectan solo las líneas de la hoja.
            // IDC y DIC indican cuándo se puede omitir cada mantenimiento.
            // Las barreras ordenan escrituras e invalidación antes de la entrada.
            unsafe {
                if ctr & (1 << 28) == 0 {
                    for addr in lines(16) {
                        asm!("dc cvau, {}", in(reg) addr, options(nostack,preserves_flags));
                    }
                }
                asm!("dsb ish", options(nostack, preserves_flags));
                if ctr & (1 << 29) == 0 {
                    for addr in lines(0) {
                        asm!("ic ivau, {}", in(reg) addr, options(nostack,preserves_flags));
                    }
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
                asm!("isb", options(nostack, preserves_flags));
            }
        }

        pub fn call(&self, state: &mut JitExecState) -> u32 {
            // SAFETY: `self.ptr` contiene código nativo de la arquitectura activa recién
            // validado y mapeado como RX; su firma ABI es
            // `extern "C" fn(*mut JitExecState) -> u32`. El llamador garantiza
            // `state.regs` con longitud >= `frame_size`.
            let entry: extern "C" fn(*mut JitExecState) -> u32 =
                unsafe { core::mem::transmute(self.ptr) };
            entry(state as *mut JitExecState)
        }

        pub const fn mapped_len(&self) -> usize {
            self.mapped_len
        }

        pub const fn code_len(&self) -> usize {
            self.code_len
        }
    }

    #[cfg(test)]
    std::thread_local! {
        static FAIL_AT: core::cell::Cell<&'static str> = const { core::cell::Cell::new("") };
        static LAST: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    #[cfg(test)]
    fn permissions(addr: usize) -> Option<String> {
        std::fs::read_to_string("/proc/self/maps")
            .unwrap()
            .lines()
            .find_map(|line| {
                let mut fields = line.split_whitespace();
                let (start, end) = fields.next()?.split_once('-')?;
                let range =
                    usize::from_str_radix(start, 16).ok()?..usize::from_str_radix(end, 16).ok()?;
                range
                    .contains(&addr)
                    .then(|| fields.next().unwrap().to_owned())
            })
    }

    #[cfg(test)]
    fn observe_mapping(ptr: *mut u8, expected: &str) -> Result<(), JitError> {
        LAST.set(ptr.addr());
        assert_eq!(permissions(ptr.addr()).as_deref(), Some(expected));
        if FAIL_AT.get() == expected {
            return Err(JitError::MemoryProtectFailed);
        }
        Ok(())
    }

    #[test]
    fn partial_failures_and_drop_release_pages() {
        for phase in ["rw-p", "r-xp", ""] {
            FAIL_AT.set(phase);
            let result = ExecutableCode::publish(&[0xc3]);
            if phase.is_empty() {
                drop(result.unwrap());
            } else {
                assert!(matches!(result, Err(JitError::MemoryProtectFailed)));
            }
            assert_ne!(LAST.get(), 0);
            assert_eq!(permissions(LAST.get()), None);
        }
    }

    #[test]
    fn denial_before_entry_uses_host_once() {
        use crate::{JitConfig, JitEngine};
        use negu_compiler::{CompileOptions, compile_to_nbc};
        let bytes = compile_to_nbc(
            "function inc(x){return x+1;} inc(2);",
            CompileOptions { emit_debug: false },
        )
        .unwrap();
        let module = negu_bytecode::decode_and_verify(&bytes).unwrap();
        let mut jit = JitEngine::new(JitConfig {
            enabled: true,
            ..Default::default()
        });
        FAIL_AT.set("rw-p");
        for _ in 0..3 {
            let result = jit.compile_or_fallback(
                &module,
                1,
                |_, _| panic!("entrada inesperada"),
                |reason| {
                    assert_eq!(reason, JitError::MemoryProtectFailed);
                    let engine = negu_engine::Engine::builder().build();
                    let mut ctx = engine.create_context().unwrap();
                    let program = engine
                        .install_module(&mut ctx, engine.load_nbc(&bytes).unwrap())
                        .unwrap();
                    engine.invoke(&mut ctx, program).unwrap()
                },
            );
            FAIL_AT.set("");
            assert_eq!(
                result.raw_bits(),
                negu_runtime::Value::from_int32(3).raw_bits()
            );
        }
        assert_eq!(jit.stats().compile_attempts, 1);
        assert_eq!(
            jit.require_native_entry(),
            Err(JitError::MemoryProtectFailed)
        );
    }

    impl Drop for ExecutableCode {
        fn drop(&mut self) {
            // SAFETY: `self` es dueño único del mapeo y nadie puede seguir
            // ejecutando tras la retirada y destrucción síncrona.
            unsafe {
                let _ = munmap(self.ptr, self.mapped_len);
            }
        }
    }
}

#[cfg(all(
    target_os = "windows",
    target_env = "msvc",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    target_pointer_width = "64"
))]
mod imp {
    use super::*;
    use core::{ffi::c_void, mem::MaybeUninit, ptr};

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 4;
    const PAGE_EXECUTE_READ: u32 = 0x20;

    #[repr(C)]
    struct SystemInfo {
        architecture: u16,
        reserved: u16,
        page_size: u32,
        min_address: *mut c_void,
        max_address: *mut c_void,
        active_mask: usize,
        processors: u32,
        processor_type: u32,
        allocation_granularity: u32,
        processor_level: u16,
        processor_revision: u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemInfo(info: *mut SystemInfo);
        fn VirtualAlloc(addr: *mut u8, len: usize, kind: u32, protect: u32) -> *mut u8;
        fn VirtualProtect(addr: *mut u8, len: usize, protect: u32, previous: *mut u32) -> i32;
        fn VirtualFree(addr: *mut u8, len: usize, kind: u32) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn FlushInstructionCache(process: *mut c_void, addr: *const u8, len: usize) -> i32;
    }

    pub fn page_size() -> usize {
        let mut info = MaybeUninit::<SystemInfo>::uninit();
        // SAFETY: GetSystemInfo inicializa el SYSTEM_INFO completo de la ABI de 64 bits.
        unsafe {
            GetSystemInfo(info.as_mut_ptr());
            info.assume_init().page_size as usize
        }
    }

    pub struct ExecutableCode {
        ptr: *mut u8,
        mapped_len: usize,
        code_len: usize,
    }

    impl ExecutableCode {
        pub fn publish(code: &[u8]) -> Result<Self, JitError> {
            if code.is_empty() {
                return Err(JitError::EmitError(String::from("búfer de código vacío")));
            }
            let mapped_len = code
                .len()
                .checked_next_multiple_of(page_size())
                .ok_or(JitError::MemoryAllocFailed)?;
            // SAFETY: reserva privada nueva, sin dirección solicitada y sin permiso de ejecución.
            let ptr = unsafe {
                VirtualAlloc(
                    ptr::null_mut(),
                    mapped_len,
                    MEM_RESERVE | MEM_COMMIT,
                    PAGE_READWRITE,
                )
            };
            if ptr.is_null() {
                return Err(JitError::MemoryAllocFailed);
            }
            let page = Self {
                ptr,
                mapped_len,
                code_len: code.len(),
            };
            let mut previous = 0;
            // SAFETY: la reserva exclusiva cubre el código y no solapa la fuente.
            // El propietario libera también las publicaciones incompletas.
            unsafe {
                ptr::copy_nonoverlapping(code.as_ptr(), ptr, code.len());
                if VirtualProtect(ptr, mapped_len, PAGE_EXECUTE_READ, &mut previous) == 0
                    || previous != PAGE_READWRITE
                    || FlushInstructionCache(GetCurrentProcess(), ptr, code.len()) == 0
                {
                    return Err(JitError::MemoryProtectFailed);
                }
            }
            Ok(page)
        }
        pub fn call(&self, state: &mut JitExecState) -> u32 {
            // SAFETY: solo se publica una hoja del emisor nativo, con la ABI del
            // destino y el marco verificado por JitEngine antes de la entrada.
            let entry: extern "C" fn(*mut JitExecState) -> u32 =
                unsafe { core::mem::transmute(self.ptr) };
            entry(state)
        }
        pub const fn mapped_len(&self) -> usize {
            self.mapped_len
        }
        pub const fn code_len(&self) -> usize {
            self.code_len
        }
    }
    impl Drop for ExecutableCode {
        fn drop(&mut self) {
            // SAFETY: MEM_RELEASE exige la dirección original y longitud cero.
            unsafe {
                let _ = VirtualFree(self.ptr, 0, MEM_RELEASE);
            }
        }
    }
}

#[cfg(not(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
)))]
mod imp {
    use super::*;

    pub enum ExecutableCode {}

    impl ExecutableCode {
        pub fn call(&self, _state: &mut JitExecState) -> u32 {
            unreachable!("ExecutableCode no se construye en esta plataforma")
        }

        pub const fn mapped_len(&self) -> usize {
            0
        }

        pub const fn code_len(&self) -> usize {
            0
        }
    }
}

pub use imp::ExecutableCode;
#[cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
pub use imp::page_size;
