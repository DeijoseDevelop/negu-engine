//! Localización de `libnegu_aot_rt.a` y enlazado del ejecutable nativo.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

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
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("libnegu_aot_rt.a"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("release/libnegu_aot_rt.a"));
            candidates.push(parent.join("debug/libnegu_aot_rt.a"));
            candidates.push(parent.join("release-size/libnegu_aot_rt.a"));
            candidates.push(parent.join("release-fast/libnegu_aot_rt.a"));
        }
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(ws) = manifest.parent().and_then(|p| p.parent()) {
        candidates.push(ws.join("target/release/libnegu_aot_rt.a"));
        candidates.push(ws.join("target/debug/libnegu_aot_rt.a"));
    }
    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    Err("no se encontró libnegu_aot_rt.a; compila con `cargo build --release --manifest-path backends/negu-aot/Cargo.toml` o pasa --rt-lib".into())
}

pub fn link_executable(
    obj_path: &Path,
    rt_lib: &Path,
    output: &Path,
    gc_sections: bool,
) -> Result<(), String> {
    let cc = env::var("CC").unwrap_or_else(|_| String::from("cc"));
    let mut cmd = Command::new(&cc);
    cmd.arg(obj_path).arg(rt_lib);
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
        return Err(format!(
            "falló el enlazado nativo ({}): {stderr}",
            out.status
        ));
    }
    Ok(())
}
