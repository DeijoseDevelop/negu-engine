//! Medición de procesos mediante el lanzador mínimo `rss-run` (C).
//!
//! Ejecutar el hijo desde `rss-run` evita que `wait4()` herede el
//! `hiwater_rss` del proceso Rust de `negu-lab` en Linux y mantiene el
//! laboratorio con cero dependencias externas y cero `unsafe` en Rust
//! (ADR-0004).

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

const MAX_STDOUT_BYTES: usize = 4096;
const MAX_STDERR_BYTES: usize = 512;
static NEXT_STAT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmapsRollup {
    pub rss_kib: u64,
    pub pss_kib: u64,
    pub private_dirty_kib: u64,
}

#[allow(dead_code)]
pub fn read_smaps_rollup(pid: &str) -> Option<SmapsRollup> {
    let text = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let mut rss = None;
    let mut pss = None;
    let mut dirty = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else {
            continue;
        };
        let Some(v) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "Rss:" => rss = Some(v),
            "Pss:" => pss = Some(v),
            "Private_Dirty:" => dirty = Some(v),
            _ => {}
        }
    }
    Some(SmapsRollup {
        rss_kib: rss?,
        pss_kib: pss?,
        private_dirty_kib: dirty?,
    })
}

pub struct Sample {
    pub wall_ns: u128,
    pub maxrss_kib: i64,
    pub parent_maxrss_kib: i64,
    pub exit_ok: bool,
    pub stdout: String,
    pub stdout_truncated: bool,
    pub stdout_invalid_utf8: bool,
    pub stderr_head: String,
}

struct FileGuard(PathBuf);

impl Drop for FileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn is_newer(src: &Path, dst: &Path) -> bool {
    let Ok(src_t) = src.metadata().and_then(|m| m.modified()) else {
        return true;
    };
    let Ok(dst_t) = dst.metadata().and_then(|m| m.modified()) else {
        return true;
    };
    src_t > dst_t
}

/// Compila `rss-run.c` con `gcc -O3 -DNDEBUG` si falta o está desactualizado.
pub fn ensure_rss_shim(source: &Path, output: &Path) -> io::Result<PathBuf> {
    if output.exists() && !is_newer(source, output) {
        return Ok(output.to_path_buf());
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    let status = Command::new("gcc")
        .args(["-O3", "-DNDEBUG", "-Wall", "-Wextra", "-o"])
        .arg(output)
        .arg(source)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "falló compilación de rss-run ({status})"
        )));
    }
    Ok(output.to_path_buf())
}

fn read_capped(mut reader: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut kept = Vec::new();
    let mut buf = [0u8; 4096];
    let mut truncated = false;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let remaining = limit.saturating_sub(kept.len());
        if remaining > 0 {
            let take = remaining.min(n);
            kept.extend_from_slice(&buf[..take]);
            if take < n {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    Ok((kept, truncated))
}

fn parse_stat_kv(text: &str) -> io::Result<(u128, i64, i64, i32, i32)> {
    let mut wall_ns = None;
    let mut maxrss_kib = None;
    let mut parent_maxrss_kib = None;
    let mut exit_code = None;
    let mut term_sig = None;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "wall_ns" => wall_ns = v.parse::<u128>().ok(),
            "maxrss_kib" => maxrss_kib = v.parse::<i64>().ok(),
            "parent_maxrss_kib" => parent_maxrss_kib = v.parse::<i64>().ok(),
            "exit_code" => exit_code = v.parse::<i32>().ok(),
            "term_sig" => term_sig = v.parse::<i32>().ok(),
            _ => {}
        }
    }
    match (wall_ns, maxrss_kib, parent_maxrss_kib, exit_code, term_sig) {
        (Some(w), Some(r), Some(p), Some(e), Some(s)) => Ok((w, r, p, e, s)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("estadísticas incompletas de rss-run: {text:?}"),
        )),
    }
}

pub fn measure_once(rss_shim: &Path, argv: &[String], cwd: Option<&Path>) -> io::Result<Sample> {
    if argv.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "argv vacío"));
    }
    let id = NEXT_STAT_ID.fetch_add(1, Ordering::Relaxed);
    let stat_path =
        std::env::temp_dir().join(format!("negu-lab-stat-{}-{id}.kv", std::process::id()));
    let _guard = FileGuard(stat_path.clone());

    let mut cmd = Command::new(rss_shim);
    cmd.arg(&stat_path)
        .args(argv)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = cmd.spawn()?;
    let stdout_pipe = child.stdout.take().expect("stdout capturado");
    let stderr_pipe = child.stderr.take().expect("stderr capturado");

    // Leer stderr en otro hilo evita interbloqueos si ambos pipes se llenan.
    let stderr_thread = thread::spawn(move || read_capped(stderr_pipe, MAX_STDERR_BYTES));
    let stdout_res = read_capped(stdout_pipe, MAX_STDOUT_BYTES);
    let status = child.wait()?;
    let stderr_res = stderr_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("hilo lector de stderr falló")));

    let (stdout_bytes, stdout_truncated) = stdout_res?;
    let (stderr_bytes, _) = stderr_res.unwrap_or_default();
    let stderr_text = String::from_utf8_lossy(&stderr_bytes);
    let stderr_head = stderr_text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .take(200)
        .collect::<String>();

    if !status.success() {
        return Err(io::Error::other(format!(
            "rss-run falló ({status}): {stderr_head}"
        )));
    }
    let stat_text = fs::read_to_string(&stat_path)?;
    let (wall_ns, maxrss_kib, parent_maxrss_kib, exit_code, term_sig) = parse_stat_kv(&stat_text)?;
    let (stdout_str, stdout_invalid_utf8) = match String::from_utf8(stdout_bytes) {
        Ok(s) => (s.trim().to_string(), false),
        Err(e) => (
            String::from_utf8_lossy(e.as_bytes()).trim().to_string(),
            true,
        ),
    };
    Ok(Sample {
        wall_ns,
        maxrss_kib,
        parent_maxrss_kib,
        exit_ok: exit_code == 0 && term_sig == 0,
        stdout: stdout_str,
        stdout_truncated,
        stdout_invalid_utf8,
        stderr_head,
    })
}

pub struct Stats {
    pub n: usize,
    pub median: f64,
    pub mean: f64,
    pub stdev: f64,
    pub min: f64,
    pub max: f64,
    pub p95: f64,
    pub p99: f64,
}

fn percentile(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (sorted.len() - 1) as f64 * pct / 100.0;
    let low = idx.floor() as usize;
    let high = (low + 1).min(sorted.len() - 1);
    sorted[low] + (sorted[high] - sorted[low]) * (idx - low as f64)
}

pub fn stats(samples: &[f64]) -> Stats {
    if samples.is_empty() {
        return Stats {
            n: 0,
            median: 0.0,
            mean: 0.0,
            stdev: 0.0,
            min: 0.0,
            max: 0.0,
            p95: 0.0,
            p99: 0.0,
        };
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    let variance =
        sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (sorted.len() - 1).max(1) as f64;
    Stats {
        n: sorted.len(),
        median: percentile(&sorted, 50.0),
        mean,
        stdev: variance.sqrt(),
        min: sorted[0],
        max: sorted[sorted.len() - 1],
        p95: percentile(&sorted, 95.0),
        p99: percentile(&sorted, 99.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn test_shim() -> (PathBuf, FileGuard) {
        let id = NEXT_STAT_ID.fetch_add(1, Ordering::Relaxed);
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../loaders/rss-run.c");
        let out =
            std::env::temp_dir().join(format!("negu-lab-test-rss-run-{}-{id}", std::process::id()));
        let built = ensure_rss_shim(&src, &out).expect("compilar rss-run");
        (built, FileGuard(out))
    }

    #[cfg(unix)]
    #[test]
    fn measures_echo_process_without_inheriting_parent_rss() {
        let (shim, _guard) = test_shim();
        // Infla el RSS del proceso de prueba en 20 MiB para demostrar que
        // rss-run impide la herencia de hiwater_rss en wait4().
        let mut bloat = vec![0u8; 20 * 1024 * 1024];
        for b in bloat.iter_mut().step_by(4096) {
            *b = 1;
        }
        std::hint::black_box(&bloat);
        let argv = vec!["echo".to_string(), "hola".to_string()];
        let sample = measure_once(&shim, &argv, None).expect("echo medible");
        assert!(sample.exit_ok);
        assert_eq!(sample.stdout, "hola");
        assert!(!sample.stdout_truncated);
        assert!(!sample.stdout_invalid_utf8);
        assert!(sample.wall_ns > 0);
        assert!(
            sample.maxrss_kib < 8192,
            "RSS del hijo heredó al padre: {} KiB (parent_shim={} KiB)",
            sample.maxrss_kib,
            sample.parent_maxrss_kib
        );
    }

    #[cfg(unix)]
    #[test]
    fn detects_truncated_and_invalid_utf8_stdout() {
        let (shim, _guard) = test_shim();
        let argv = vec![
            "sh".to_string(),
            "-c".to_string(),
            "printf '\\377'; head -c 5000 /dev/zero | tr '\\0' 'a'".to_string(),
        ];
        let sample = measure_once(&shim, &argv, None).expect("sh medible");
        assert!(sample.exit_ok);
        assert!(sample.stdout_truncated);
        assert!(sample.stdout_invalid_utf8);
    }

    #[cfg(unix)]
    #[test]
    fn captures_stderr_on_child_failure() {
        let (shim, _guard) = test_shim();
        let argv = vec![
            "sh".to_string(),
            "-c".to_string(),
            "echo boom >&2; exit 7".to_string(),
        ];
        let sample = measure_once(&shim, &argv, None).expect("fallo medible");
        assert!(!sample.exit_ok);
        assert_eq!(sample.stderr_head, "boom");
    }

    #[test]
    fn stats_handles_empty_constant_and_percentiles() {
        assert_eq!(stats(&[]).n, 0);
        let c = stats(&[5.0, 5.0, 5.0]);
        assert_eq!(c.median, 5.0);
        assert_eq!(c.stdev, 0.0);
        assert_eq!(c.p99, 5.0);
        let seq: Vec<f64> = (1..=10).map(|v| v as f64).collect();
        let s = stats(&seq);
        assert_eq!(s.n, 10);
        assert_eq!(s.median, 5.5);
        assert!((s.p95 - 9.55).abs() < 1e-9);
        assert!((s.p99 - 9.91).abs() < 1e-9);
    }
}
