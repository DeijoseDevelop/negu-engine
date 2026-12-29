//! Localización de `libnegu_aot_rt.a` y enlazado del ejecutable nativo.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const MSVC_TARGET: Option<&str> =
    if cfg!(all(target_env = "msvc", target_arch = "aarch64")) {
        Some("aarch64-pc-windows-msvc")
    } else if cfg!(all(target_env = "msvc", target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    };

pub fn locate_rt_lib(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(format!("no existe libnegu_aot_rt en: {}", p.display()));
    }
    if let Ok(env_path) = env::var("NEGU_AOT_RT_LIB") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Ok(p);
        }
    }
    let name = if cfg!(target_env = "msvc") {
        "negu_aot_rt.lib"
    } else {
        "libnegu_aot_rt.a"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(name));
        if let Some(parent) = dir.parent() {
            for profile in ["release", "debug", "release-size", "release-fast"] {
                candidates.push(parent.join(profile).join(name));
            }
        }
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(ws) = manifest.parent().and_then(|p| p.parent()) {
        candidates.push(ws.join("target/release").join(name));
        candidates.push(ws.join("target/debug").join(name));
    }
    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    Err(format!(
        "no se encontró {name}; compila con `cargo build --release --manifest-path backends/negu-aot/Cargo.toml` o pasa --rt-lib"
    ))
}

pub fn link_executable(
    obj_path: &Path,
    rt_lib: &Path,
    output: &Path,
    gc_sections: bool,
) -> Result<(), String> {
    let cc = if MSVC_TARGET.is_some() {
        env::var("CLANG").unwrap_or_else(|_| String::from("clang"))
    } else {
        env::var("CC").unwrap_or_else(|_| String::from("cc"))
    };
    let mut cmd = Command::new(&cc);
    cmd.arg(obj_path).arg(rt_lib);
    if let Some(target) = MSVC_TARGET {
        // Clang valida las entradas posicionales antes de que link.exe consulte LIB.
        // El runtime estático de Rust usa el CRT dinámico también en release.
        cmd.arg(format!("--target={target}")).arg("-nostdlib");
        for lib in [
            "msvcrt", "oldnames", "kernel32", "ntdll", "userenv", "ws2_32", "dbghelp",
        ] {
            cmd.arg("-Xlinker").arg(format!("/defaultlib:{lib}.lib"));
        }
    }
    if gc_sections {
        #[cfg(target_os = "linux")]
        cmd.arg("-Wl,--gc-sections");
        #[cfg(target_os = "macos")]
        cmd.arg("-Wl,-dead_strip");
    }
    #[cfg(target_os = "linux")]
    cmd.args(["-lpthread", "-ldl", "-lm"]);
    #[cfg(target_os = "macos")]
    cmd.arg("-lm");
    cmd.arg("-o").arg(output);
    let out = cmd
        .output()
        .map_err(|e| format!("no se pudo ejecutar linker `{cc}`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "falló el enlazado nativo ({}): {stdout}{stderr}",
            out.status
        ));
    }
    Ok(())
}
