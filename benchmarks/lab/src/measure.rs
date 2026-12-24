//! Medición de procesos: tiempo de pared vía Instant y pico de RSS vía
//! wait4/rusage. El unsafe se concentra en `reap` y está justificado en
//! ADR-0002: std no expone wait4 y no existe alternativa exacta para el
//! pico de memoria de un hijo concreto.

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::Instant;

pub struct Sample {
    pub wall_ns: u128,
    pub maxrss_kib: i64,
    pub exit_ok: bool,
    pub stdout: String,
}

/// Reapea al hijo `pid` y devuelve (status, ru_maxrss). Único unsafe del
/// crate: wait4 no muta memoria de Rust fuera de las dos variables creadas
/// aquí, cuya validez está garantizada por construcción.
#[allow(unsafe_code)]
fn reap(pid: i32) -> io::Result<(i32, i64)> {
    let mut status: libc::c_int = 0;
    // SAFETY: ambos punteros apuntan a variables locales válidas y wait4
    // no retiene referencias tras retornar. rusage es un agregado C de
    // enteros, así que la inicialización en cero es válida.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((status, usage.ru_maxrss))
}

pub fn measure_once(argv: &[String]) -> io::Result<Sample> {
    let start = Instant::now();
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pid = child.id() as i32;
    let mut stdout = Vec::new();
    // Leer antes de esperar evita el bloqueo mutuo si el hijo llena el
    // búfer del pipe; EOF implica que el hijo terminó o cerró stdout.
    child
        .stdout
        .take()
        .expect("stdout capturado")
        .read_to_end(&mut stdout)?;
    let (status, maxrss_kib) = reap(pid)?;
    let wall_ns = start.elapsed().as_nanos();
    let exited = status & 0x7f == 0;
    let exit_code = (status >> 8) & 0xff;
    Ok(Sample {
        wall_ns,
        maxrss_kib,
        exit_ok: exited && exit_code == 0,
        stdout: String::from_utf8_lossy(&stdout)
            .trim()
            .chars()
            .take(200)
            .collect(),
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

    #[test]
    fn measures_echo_process() {
        let argv = vec!["echo".to_string(), "hola".to_string()];
        let sample = measure_once(&argv).expect("echo medible");
        assert!(sample.exit_ok);
        assert_eq!(sample.stdout, "hola");
        assert!(sample.maxrss_kib > 0);
        assert!(sample.wall_ns > 0);
    }

    #[test]
    fn stats_of_constant_series() {
        let s = stats(&[5.0, 5.0, 5.0]);
        assert_eq!(s.median, 5.0);
        assert_eq!(s.stdev, 0.0);
        assert_eq!(s.p99, 5.0);
    }
}
