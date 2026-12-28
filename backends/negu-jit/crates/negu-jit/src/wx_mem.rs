//! Único módulo con `#![allow(unsafe_code)]` en `backends/negu-jit/`.
//!
//! Reserva páginas anónimas con `PROT_READ | PROT_WRITE`, escribe el código
//! verificado y cambia los permisos a `PROT_READ | PROT_EXEC` (`W^X` estricto:
//! jamás `RWX` simultáneo). Cero dependencias externas (`libc`).

#![allow(unsafe_code)]

use crate::abi::JitExecState;
use crate::config::JitError;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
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
            if ptr.is_null() || ptr == MAP_FAILED {
                return Err(JitError::MemoryAllocFailed);
            }

            // SAFETY: `ptr` apunta a `mapped_len` bytes recién mapeados como RW
            // y exclusivos de este propietario; `code.len() <= mapped_len`.
            unsafe {
                ptr::write_bytes(ptr, 0xCC, mapped_len);
                ptr::copy_nonoverlapping(code.as_ptr(), ptr, code.len());
            }

            // SAFETY: Se retira `PROT_WRITE` y se concede `PROT_EXEC` tras
            // concluir toda escritura; en x86-64 la coherencia I-cache es
            // garantizada por hardware.
            let rc = unsafe { mprotect(ptr, mapped_len, PROT_READ | PROT_EXEC) };
            if rc != 0 {
                // SAFETY: `ptr` y `mapped_len` provienen del `mmap` anterior y
                // no han sido publicados ni liberados.
                unsafe {
                    let _ = munmap(ptr, mapped_len);
                }
                return Err(JitError::MemoryProtectFailed);
            }

            Ok(Self {
                ptr,
                mapped_len,
                code_len: code.len(),
            })
        }

        pub fn call(&self, state: &mut JitExecState) -> u32 {
            // SAFETY: `self.ptr` contiene código nativo x86-64 System V recién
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

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
mod imp {
    use super::*;

    pub fn page_size() -> usize {
        4096
    }

    pub struct ExecutableCode;

    impl ExecutableCode {
        pub fn publish(_code: &[u8]) -> Result<Self, JitError> {
            Err(JitError::UnsupportedPlatform)
        }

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

pub use imp::{ExecutableCode, page_size};
