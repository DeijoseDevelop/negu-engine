//! Ensayos emparejados AB/BA reproducibles con bootstrap de pares completos (`R2`, `ADR-0097`).
//!
//! Cero dependencias externas y cero `unsafe`. Reutiliza `rss-run` para evitar
//! herencia de `hiwater_rss` y mantiene las salidas, pares incompletos e
//! intervalos simultáneos explícitos en los reportes JSON y Markdown.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::manifest::Engine;
use crate::measure::{self, Sample};
use crate::report::{fmt_kib, fmt_ns, json_escape};
use crate::setup::{git_head, log};
use crate::{
    DirGuard, EXTENDED_WORKLOADS, PROMOTION_WORKLOADS, WORKLOADS, bench_dir, binary_sections,
    capture_env, compile_bytecode, engine_binary, execution_argv, linked_libs, utc_timestamp,
    workspace_dirty, workspace_root,
};

pub const DEFAULT_SEED: u64 = 0x4e45_4755_5232_0001;
pub const DEFAULT_PAIRS: usize = 30;
pub const DEFAULT_STARTUP_PAIRS: usize = 100;
pub const DEFAULT_WARMUP: usize = 1;
pub const DEFAULT_BOOTSTRAP: usize = 10_000;
pub const DEFAULT_MARGIN: f64 = 0.05;
pub const DEFAULT_REG_MARGIN: f64 = 0.03;

/// Generador pseudoaleatorio determinista `SplitMix64` (cero dependencias).
#[derive(Clone, Debug)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            return 0;
        }
        (self.next_u64() % upper as u64) as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairOrder {
    Ab,
    Ba,
}

impl PairOrder {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ab => "AB",
            Self::Ba => "BA",
        }
    }
}

/// Genera un orden exactamente balanceado AB/BA y lo baraja con `seed`.
pub fn build_schedule(pairs: usize, seed: u64) -> Vec<PairOrder> {
    let ab_count = pairs / 2;
    let mut order = Vec::with_capacity(pairs);
    for i in 0..pairs {
        order.push(if i < ab_count {
            PairOrder::Ab
        } else {
            PairOrder::Ba
        });
    }
    let mut rng = SplitMix64::new(seed);
    for i in (1..order.len()).rev() {
        let j = rng.gen_range(i + 1);
        order.swap(i, j);
    }
    order
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryKind {
    Default,
    T0,
    T1,
    Nano,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndpointSpec {
    Engine { name: String, tier: Option<String> },
    Binary { path: PathBuf, kind: BinaryKind },
}

impl EndpointSpec {
    pub fn parse(raw: &str, engines: &BTreeMap<String, Engine>) -> io::Result<Self> {
        if let Some(rest) = raw.strip_prefix("bin:") {
            let (path_str, kind) = if let Some(p) = rest.strip_suffix(":t0") {
                (p, BinaryKind::T0)
            } else if let Some(p) = rest.strip_suffix(":t1") {
                (p, BinaryKind::T1)
            } else if let Some(p) = rest.strip_suffix(":nano") {
                (p, BinaryKind::Nano)
            } else {
                (rest, BinaryKind::Default)
            };
            if path_str.is_empty() {
                return Err(io::Error::other(format!("ruta vacía en bin:: {raw}")));
            }
            return Ok(Self::Binary {
                path: PathBuf::from(path_str),
                kind,
            });
        }
        let (name, tier) = if let Some((n, t)) = raw.split_once(':') {
            if t != "t0" && t != "t1" {
                return Err(io::Error::other(format!(
                    "nivel inválido '{t}' en '{raw}' (use t0 o t1)"
                )));
            }
            (n, Some(t.to_string()))
        } else {
            (raw, None)
        };
        let valid_known = engines.contains_key(name) || name == "negu-nano" || name == "negu-full";
        if !valid_known {
            return Err(io::Error::other(format!(
                "motor desconocido en paired: '{name}'"
            )));
        }
        Ok(Self::Engine {
            name: name.to_string(),
            tier,
        })
    }

    pub fn label(&self) -> String {
        match self {
            Self::Engine {
                name,
                tier: Some(t),
            } => format!("{name}:{t}"),
            Self::Engine { name, tier: None } => name.clone(),
            Self::Binary { path, kind } => {
                let suffix = match kind {
                    BinaryKind::Default => "",
                    BinaryKind::T0 => ":t0",
                    BinaryKind::T1 => ":t1",
                    BinaryKind::Nano => ":nano",
                };
                format!("bin:{}{suffix}", path.display())
            }
        }
    }

    fn effective_tier<'a>(&'a self, default_tier: &'a str) -> &'a str {
        match self {
            Self::Engine { name, tier } => {
                if name == "negu-nano" {
                    "t0"
                } else {
                    tier.as_deref().unwrap_or(default_tier)
                }
            }
            Self::Binary { kind, .. } => match kind {
                BinaryKind::T0 | BinaryKind::Nano => "t0",
                BinaryKind::T1 | BinaryKind::Default => default_tier,
            },
        }
    }

    fn uses_negu_nbc(&self, engines: &BTreeMap<String, Engine>) -> bool {
        match self {
            Self::Binary { .. } => true,
            Self::Engine { name, .. } => {
                name == "negu-nano"
                    || name == "negu-full"
                    || engines.get(name).is_some_and(|e| e.build == "cargo")
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct PairSample {
    pub index: usize,
    pub order: PairOrder,
    pub base_wall_ns: u128,
    pub cand_wall_ns: u128,
    pub base_maxrss_kib: i64,
    pub cand_maxrss_kib: i64,
    pub base_stdout: String,
    pub cand_stdout: String,
    pub valid: bool,
    pub invalid_reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ExtendedStats {
    pub n: usize,
    pub median: f64,
    pub mean: f64,
    pub stdev: f64,
    pub iqr: f64,
    pub min: f64,
    pub max: f64,
    pub p95: f64,
    pub p99: f64,
}

fn percentile_sorted(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (sorted.len() - 1) as f64 * pct / 100.0;
    let low = idx.floor() as usize;
    let high = (low + 1).min(sorted.len() - 1);
    sorted[low] + (sorted[high] - sorted[low]) * (idx - low as f64)
}

fn compute_stats(samples: &[f64]) -> ExtendedStats {
    if samples.is_empty() {
        return ExtendedStats {
            n: 0,
            median: 0.0,
            mean: 0.0,
            stdev: 0.0,
            iqr: 0.0,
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
    ExtendedStats {
        n: sorted.len(),
        median: percentile_sorted(&sorted, 50.0),
        mean,
        stdev: variance.sqrt(),
        iqr: percentile_sorted(&sorted, 75.0) - percentile_sorted(&sorted, 25.0),
        min: sorted[0],
        max: sorted[sorted.len() - 1],
        p95: percentile_sorted(&sorted, 95.0),
        p99: percentile_sorted(&sorted, 99.0),
    }
}

#[derive(Clone, Debug)]
pub struct PairedSummary {
    pub workload: String,
    pub n_requested: usize,
    pub n_valid: usize,
    pub n_invalid: usize,
    pub invalid_reasons: BTreeMap<String, usize>,
    pub has_output_error: bool,
    pub stdout_ref: Option<String>,
    pub base_wall: ExtendedStats,
    pub cand_wall: ExtendedStats,
    pub base_rss: ExtendedStats,
    pub cand_rss: ExtendedStats,
    pub wall_ratio: f64,
    pub wall_ci95: (f64, f64),
    pub wall_ci_bonf: (f64, f64),
    pub bonferroni_pct: f64,
    pub rss_ratio: f64,
    pub rss_ci95: (f64, f64),
    pub first_pair_ns: Option<(u128, u128)>,
    pub verdict: String,
}

fn validate_pair(
    base: &Sample,
    cand: &Sample,
    expected_stdout: Option<&str>,
) -> Option<&'static str> {
    if !base.exit_ok {
        return Some("base_failed");
    }
    if !cand.exit_ok {
        return Some("cand_failed");
    }
    if base.stdout_truncated || cand.stdout_truncated {
        return Some("stdout_truncated");
    }
    if base.stdout_invalid_utf8 || cand.stdout_invalid_utf8 {
        return Some("stdout_invalid_utf8");
    }
    if base.stdout != cand.stdout {
        return Some("stdout_mismatch");
    }
    if let Some(exp) = expected_stdout
        && base.stdout != exp
    {
        return Some("reference_mismatch");
    }
    None
}

fn is_output_reason(reason: &str) -> bool {
    matches!(
        reason,
        "stdout_mismatch" | "stdout_truncated" | "stdout_invalid_utf8" | "reference_mismatch"
    )
}

fn bootstrap_ratio_ci(
    pairs: &[(f64, f64)],
    iterations: usize,
    bonferroni_m: usize,
    seed: u64,
) -> ((f64, f64), (f64, f64)) {
    let n = pairs.len();
    if n == 0 || iterations == 0 {
        return ((f64::NAN, f64::NAN), (f64::NAN, f64::NAN));
    }
    let mut rng = SplitMix64::new(seed);
    let mut base_buf = vec![0.0f64; n];
    let mut cand_buf = vec![0.0f64; n];
    let mut ratios = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        for i in 0..n {
            let pick = rng.gen_range(n);
            base_buf[i] = pairs[pick].0;
            cand_buf[i] = pairs[pick].1;
        }
        base_buf.sort_by(f64::total_cmp);
        cand_buf.sort_by(f64::total_cmp);
        let b_med = percentile_sorted(&base_buf, 50.0);
        let c_med = percentile_sorted(&cand_buf, 50.0);
        if b_med > 0.0 {
            ratios.push(c_med / b_med);
        }
    }
    if ratios.is_empty() {
        return ((f64::NAN, f64::NAN), (f64::NAN, f64::NAN));
    }
    ratios.sort_by(f64::total_cmp);
    let ci95 = (
        percentile_sorted(&ratios, 2.5),
        percentile_sorted(&ratios, 97.5),
    );
    let m = bonferroni_m.max(1) as f64;
    let half_tail_pct = (0.05 / m) * 50.0;
    let ci_bonf = (
        percentile_sorted(&ratios, half_tail_pct),
        percentile_sorted(&ratios, 100.0 - half_tail_pct),
    );
    (ci95, ci_bonf)
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_pairs(
    workload: &str,
    samples: &[PairSample],
    first_pair_ns: Option<(u128, u128)>,
    bootstrap_iters: usize,
    bonferroni_m: usize,
    margin: f64,
    reg_margin: f64,
    seed: u64,
) -> PairedSummary {
    let mut base_walls = Vec::new();
    let mut cand_walls = Vec::new();
    let mut base_rss = Vec::new();
    let mut cand_rss = Vec::new();
    let mut wall_pairs = Vec::new();
    let mut rss_pairs = Vec::new();
    let mut invalid_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut has_output_error = false;
    let mut stdout_ref: Option<String> = None;

    for s in samples {
        if !s.valid {
            let reason = s
                .invalid_reason
                .clone()
                .unwrap_or_else(|| "unknown".to_string());
            if is_output_reason(&reason) {
                has_output_error = true;
            }
            *invalid_reasons.entry(reason).or_default() += 1;
            continue;
        }
        if s.base_stdout != s.cand_stdout {
            has_output_error = true;
            *invalid_reasons
                .entry("stdout_mismatch".to_string())
                .or_default() += 1;
            continue;
        }
        match &stdout_ref {
            None => stdout_ref = Some(s.base_stdout.clone()),
            Some(prev) if prev != &s.base_stdout => {
                has_output_error = true;
                *invalid_reasons
                    .entry("stdout_mismatch".to_string())
                    .or_default() += 1;
                continue;
            }
            Some(_) => {}
        }
        let bw = s.base_wall_ns as f64;
        let cw = s.cand_wall_ns as f64;
        let br = s.base_maxrss_kib as f64;
        let cr = s.cand_maxrss_kib as f64;
        base_walls.push(bw);
        cand_walls.push(cw);
        base_rss.push(br);
        cand_rss.push(cr);
        wall_pairs.push((bw, cw));
        rss_pairs.push((br, cr));
    }

    let n_requested = samples.len();
    let n_valid = wall_pairs.len();
    let n_invalid = n_requested.saturating_sub(n_valid);
    let base_wall_stats = compute_stats(&base_walls);
    let cand_wall_stats = compute_stats(&cand_walls);
    let base_rss_stats = compute_stats(&base_rss);
    let cand_rss_stats = compute_stats(&cand_rss);

    let wall_ratio = if n_valid > 0 && base_wall_stats.median > 0.0 {
        cand_wall_stats.median / base_wall_stats.median
    } else {
        f64::NAN
    };
    let rss_ratio = if n_valid > 0 && base_rss_stats.median > 0.0 {
        cand_rss_stats.median / base_rss_stats.median
    } else {
        f64::NAN
    };
    let (wall_ci95, wall_ci_bonf) =
        bootstrap_ratio_ci(&wall_pairs, bootstrap_iters, bonferroni_m, seed);
    let (rss_ci95, _) = bootstrap_ratio_ci(
        &rss_pairs,
        bootstrap_iters.min(2_000),
        bonferroni_m,
        seed ^ 0x55aa_55aa_1234_5678,
    );
    let bonferroni_pct = (1.0 - 0.05 / bonferroni_m.max(1) as f64) * 100.0;

    let verdict = if n_valid == 0 || has_output_error {
        "invalid"
    } else if n_invalid == 0 && wall_ci95.1 < 1.0 && (1.0 - wall_ratio) >= margin {
        if wall_ci_bonf.1 < 1.0 {
            "confirmed_simultaneous"
        } else {
            "confirmed_improvement"
        }
    } else if wall_ci95.0 > 1.0 && (wall_ratio - 1.0) >= reg_margin {
        "confirmed_regression"
    } else {
        "inconclusive"
    }
    .to_string();

    PairedSummary {
        workload: workload.to_string(),
        n_requested,
        n_valid,
        n_invalid,
        invalid_reasons,
        has_output_error,
        stdout_ref,
        base_wall: base_wall_stats,
        cand_wall: cand_wall_stats,
        base_rss: base_rss_stats,
        cand_rss: cand_rss_stats,
        wall_ratio,
        wall_ci95,
        wall_ci_bonf,
        bonferroni_pct,
        rss_ratio,
        rss_ci95,
        first_pair_ns,
        verdict,
    }
}

fn sha256_file(path: &Path) -> String {
    Command::new("sha256sum")
        .arg(path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .next()
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unavailable".to_string())
}

fn parse_u64_seed(raw: &str) -> io::Result<u64> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
            .map_err(|e| io::Error::other(format!("semilla hex inválida '{raw}': {e}")))
    } else {
        raw.parse::<u64>()
            .map_err(|e| io::Error::other(format!("semilla inválida '{raw}': {e}")))
    }
}

fn ensure_engine_meta(
    spec: &EndpointSpec,
    engines: &BTreeMap<String, Engine>,
) -> io::Result<(PathBuf, String)> {
    match spec {
        EndpointSpec::Binary { path, .. } => {
            if !path.exists() {
                return Err(io::Error::other(format!(
                    "binario no encontrado: {}",
                    path.display()
                )));
            }
            Ok((path.clone(), sha256_file(path)))
        }
        EndpointSpec::Engine { name, .. } => {
            let engine = engines
                .get(name)
                .ok_or_else(|| io::Error::other(format!("motor desconocido: {name}")))?;
            let bin = engine_binary(name, engine);
            if !bin.exists() {
                return Err(io::Error::other(format!(
                    "binario de {name} no existe en {} (compilar/setup primero)",
                    bin.display()
                )));
            }
            let sha = sha256_file(&bin);
            Ok((bin, sha))
        }
    }
}

fn endpoint_argv(
    spec: &EndpointSpec,
    engines: &BTreeMap<String, Engine>,
    input: &Path,
    bytecode: bool,
) -> Vec<String> {
    match spec {
        EndpointSpec::Engine { name, tier } => {
            let engine = &engines[name];
            let effective =
                tier.as_deref()
                    .unwrap_or(if name == "negu-nano" { "t0" } else { "t1" });
            execution_argv(name, engine, input, bytecode, effective)
        }
        EndpointSpec::Binary { path, kind } => {
            let p = path.to_string_lossy().into_owned();
            let inp = input.to_string_lossy().into_owned();
            match kind {
                BinaryKind::Nano => vec![p, inp],
                BinaryKind::T0 => vec![p, "run".into(), inp, "--tier".into(), "t0".into()],
                BinaryKind::T1 => vec![p, "run".into(), inp, "--tier".into(), "t1".into()],
                BinaryKind::Default => vec![p, "run".into(), inp],
            }
        }
    }
}

fn compile_for_endpoint(
    spec: &EndpointSpec,
    engines: &BTreeMap<String, Engine>,
    vendor: &Path,
    workloads_dir: &Path,
    source_file: &str,
    bc_dir: &Path,
    shared_nbc: &mut BTreeMap<String, PathBuf>,
) -> io::Result<PathBuf> {
    if spec.uses_negu_nbc(engines) {
        if let Some(p) = shared_nbc.get(source_file) {
            return Ok(p.clone());
        }
        let negu = engines
            .get("negu")
            .ok_or_else(|| io::Error::other("falta motor negu en engines.toml"))?;
        let out = bc_dir.join(format!(
            "shared-{}.nbc",
            source_file.trim_end_matches(".js")
        ));
        let compiled = compile_bytecode(negu, vendor, "negu", workloads_dir, source_file, &out);
        if compiled.is_none() {
            return Err(io::Error::other(format!(
                "falló compilación compartida .nbc para {source_file}"
            )));
        }
        shared_nbc.insert(source_file.to_string(), out.clone());
        return Ok(out);
    }
    let EndpointSpec::Engine { name, .. } = spec else {
        unreachable!("Binary siempre usa .nbc");
    };
    let engine = &engines[name];
    if !engine.has_bytecode_pipeline() {
        return Err(io::Error::other(format!(
            "{name} no tiene pipeline de bytecode"
        )));
    }
    let out = bc_dir.join(format!(
        "{name}-{}.{}",
        source_file.trim_end_matches(".js"),
        engine.bc_ext
    ));
    if !out.exists() {
        let compiled = compile_bytecode(engine, vendor, name, workloads_dir, source_file, &out);
        if compiled.is_none() {
            return Err(io::Error::other(format!(
                "falló compilación de {name} para {source_file}"
            )));
        }
    }
    Ok(out)
}

fn fmt_opt_f64(v: f64, digits: usize) -> String {
    if v.is_finite() {
        format!("{v:.digits$}")
    } else {
        "null".to_string()
    }
}

fn stats_json(name: &str, s: &ExtendedStats) -> String {
    format!(
        "\"{name}\": {{\"n\": {}, \"median\": {:.0}, \"mean\": {:.1}, \"stdev\": {:.1}, \
         \"iqr\": {:.1}, \"min\": {:.0}, \"max\": {:.0}, \"p95\": {:.0}, \"p99\": {:.0}}}",
        s.n, s.median, s.mean, s.stdev, s.iqr, s.min, s.max, s.p95, s.p99
    )
}

fn render_paired_markdown(
    env_header: &str,
    base_label: &str,
    cand_label: &str,
    mode: &str,
    summaries: &[PairedSummary],
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Ensayo emparejado: `{cand_label}` / `{base_label}` ({mode})\n"
    );
    let _ = writeln!(out, "{env_header}\n");
    let bonf_pct = summaries.first().map(|s| s.bonferroni_pct).unwrap_or(99.5);
    let _ = writeln!(
        out,
        "| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95% | IC {bonf_pct:.1}% | RSS base | RSS cand | Veredicto |\n\
         |---|---:|---:|---:|---:|---|---|---:|---:|---|"
    );
    let mut confirmed_sim = 0usize;
    let mut confirmed_95 = 0usize;
    let mut regressions = 0usize;
    let mut invalids = 0usize;
    let mut desc_wins = 0usize;
    for s in summaries {
        if s.wall_ratio.is_finite() && s.wall_ratio < 1.0 && !s.has_output_error {
            desc_wins += 1;
        }
        match s.verdict.as_str() {
            "confirmed_simultaneous" => {
                confirmed_sim += 1;
                confirmed_95 += 1;
            }
            "confirmed_improvement" => confirmed_95 += 1,
            "confirmed_regression" => regressions += 1,
            "invalid" => invalids += 1,
            _ => {}
        }
        let ratio_s = if s.wall_ratio.is_finite() {
            format!("{:.3}×", s.wall_ratio)
        } else {
            "—".to_string()
        };
        let ci95_s = if s.wall_ci95.0.is_finite() {
            format!("[{:.3}, {:.3}]", s.wall_ci95.0, s.wall_ci95.1)
        } else {
            "—".to_string()
        };
        let cib_s = if s.wall_ci_bonf.0.is_finite() {
            format!("[{:.3}, {:.3}]", s.wall_ci_bonf.0, s.wall_ci_bonf.1)
        } else {
            "—".to_string()
        };
        let _ = writeln!(
            out,
            "| {} | {}/{} | {} | {} | {ratio_s} | {ci95_s} | {cib_s} | {} | {} | `{}` |",
            s.workload,
            s.n_valid,
            s.n_invalid,
            fmt_ns(s.base_wall.median),
            fmt_ns(s.cand_wall.median),
            fmt_kib(s.base_rss.median),
            fmt_kib(s.cand_rss.median),
            s.verdict
        );
    }
    let _ = writeln!(
        out,
        "\n**Resumen.** Descriptivo (ratio < 1): {desc_wins}/{}. Confirmadas IC 95%: {confirmed_95}/{}. \
         Confirmadas simultáneas (IC {bonf_pct:.1}%): {confirmed_sim}/{}. Regresiones confirmadas: {regressions}. Inválidas: {invalids}.",
        summaries.len(),
        summaries.len(),
        summaries.len()
    );
    out.push_str("\n## Dispersión y colas (p95 / p99 / IQR)\n\n");
    out.push_str("| Carga | Base stdev · IQR · p95 · p99 | Cand stdev · IQR · p95 · p99 | Motivos inválidos |\n|---|---|---|---|\n");
    for s in summaries {
        let reasons = if s.invalid_reasons.is_empty() {
            "—".to_string()
        } else {
            s.invalid_reasons
                .iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            out,
            "| {} | {} · {} · {} · {} | {} · {} · {} · {} | {reasons} |",
            s.workload,
            fmt_ns(s.base_wall.stdev),
            fmt_ns(s.base_wall.iqr),
            fmt_ns(s.base_wall.p95),
            fmt_ns(s.base_wall.p99),
            fmt_ns(s.cand_wall.stdev),
            fmt_ns(s.cand_wall.iqr),
            fmt_ns(s.cand_wall.p95),
            fmt_ns(s.cand_wall.p99),
        );
    }
    out
}

pub fn cmd_paired(engines: &mut BTreeMap<String, Engine>, args: &[String]) -> io::Result<()> {
    let mut base_raw: Option<String> = None;
    let mut cand_raw: Option<String> = None;
    let mut mode = "bytecode";
    let mut suite = "base";
    let mut workload_filter: Vec<String> = Vec::new();
    let mut pairs = DEFAULT_PAIRS;
    let mut startup_pairs = DEFAULT_STARTUP_PAIRS;
    let mut warmup = DEFAULT_WARMUP;
    let mut seed = DEFAULT_SEED;
    let mut bootstrap = DEFAULT_BOOTSTRAP;
    let mut margin = DEFAULT_MARGIN;
    let mut reg_margin = DEFAULT_REG_MARGIN;
    let mut bonferroni_m_override: Option<usize> = None;
    let mut out_name: Option<String> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--base" => {
                base_raw = args.get(i + 1).cloned();
                i += 2;
            }
            "--cand" => {
                cand_raw = args.get(i + 1).cloned();
                i += 2;
            }
            "--mode" => {
                match args.get(i + 1).map(String::as_str) {
                    Some("source") => mode = "source",
                    Some("bytecode") => mode = "bytecode",
                    _ => return Err(io::Error::other("se esperaba --mode source|bytecode")),
                }
                i += 2;
            }
            "--suite" => {
                match args.get(i + 1).map(String::as_str) {
                    Some("base") => suite = "base",
                    Some("extended") => suite = "extended",
                    Some("promotion") => suite = "promotion",
                    _ => {
                        return Err(io::Error::other(
                            "se esperaba --suite base|extended|promotion",
                        ));
                    }
                }
                i += 2;
            }
            "--workload" => {
                let w = args
                    .get(i + 1)
                    .ok_or_else(|| io::Error::other("falta valor para --workload"))?;
                workload_filter.push(w.clone());
                i += 2;
            }
            "--pairs" => {
                pairs = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .filter(|&n| n >= 1)
                    .ok_or_else(|| io::Error::other("--pairs inválido"))?;
                i += 2;
            }
            "--startup-pairs" => {
                startup_pairs = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .filter(|&n| n >= 1)
                    .ok_or_else(|| io::Error::other("--startup-pairs inválido"))?;
                i += 2;
            }
            "--warmup" => {
                warmup = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| io::Error::other("--warmup inválido"))?;
                i += 2;
            }
            "--seed" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| io::Error::other("falta valor para --seed"))?;
                seed = parse_u64_seed(raw)?;
                i += 2;
            }
            "--bootstrap" => {
                bootstrap = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .filter(|&n| n >= 100)
                    .ok_or_else(|| io::Error::other("--bootstrap debe ser >= 100"))?;
                i += 2;
            }
            "--margin" => {
                margin = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| io::Error::other("--margin inválido"))?;
                i += 2;
            }
            "--reg-margin" => {
                reg_margin = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| io::Error::other("--reg-margin inválido"))?;
                i += 2;
            }
            "--bonferroni-m" => {
                bonferroni_m_override = Some(
                    args.get(i + 1)
                        .and_then(|s| s.parse().ok())
                        .filter(|&n| n >= 1)
                        .ok_or_else(|| io::Error::other("--bonferroni-m inválido"))?,
                );
                i += 2;
            }
            "--out-name" => {
                out_name = args.get(i + 1).cloned();
                i += 2;
            }
            other => {
                return Err(io::Error::other(format!(
                    "opción desconocida en paired: {other}"
                )));
            }
        }
    }

    let base_raw = base_raw.ok_or_else(|| io::Error::other("falta --base <spec>"))?;
    let cand_raw = cand_raw.ok_or_else(|| io::Error::other("falta --cand <spec>"))?;

    for (name, family) in [("negu-nano", "compactos"), ("negu-full", "aplicaciones")] {
        if !engines.contains_key(name) {
            let mut profile = engines
                .get("negu")
                .ok_or_else(|| io::Error::other("falta negu en engines.toml"))?
                .clone();
            profile.family = family.into();
            engines.insert(name.into(), profile);
        }
    }

    let base_spec = EndpointSpec::parse(&base_raw, engines)?;
    let cand_spec = EndpointSpec::parse(&cand_raw, engines)?;
    let base_label = base_spec.label();
    let cand_label = cand_spec.label();

    let (base_bin, base_sha256) = ensure_engine_meta(&base_spec, engines)?;
    let (cand_bin, cand_sha256) = ensure_engine_meta(&cand_spec, engines)?;

    let suite_workloads: &[&str] = match suite {
        "promotion" => &PROMOTION_WORKLOADS,
        "extended" => &EXTENDED_WORKLOADS,
        _ => &WORKLOADS,
    };
    let active_workloads: Vec<&str> = suite_workloads
        .iter()
        .copied()
        .filter(|w| workload_filter.is_empty() || workload_filter.iter().any(|f| f == w))
        .collect();
    if active_workloads.is_empty() {
        return Err(io::Error::other("ninguna carga coincide con --workload"));
    }
    let bonferroni_m = bonferroni_m_override.unwrap_or_else(|| active_workloads.len().max(10));

    let vendor = bench_dir().join("vendor");
    let workloads_dir = bench_dir().join("workloads");
    let rss_shim = measure::ensure_rss_shim(
        &workspace_root().join("benchmarks/loaders/rss-run.c"),
        &vendor.join("tools/rss-run"),
    )?;
    let env = capture_env();
    let root = workspace_root();
    let git_sha = git_head(&root);
    let dirty = workspace_dirty(&root).unwrap_or(true);

    let bc_dir = std::env::temp_dir().join(format!("negu-lab-paired-bc-{}", std::process::id()));
    fs::create_dir_all(&bc_dir)?;
    let _bc_guard = DirGuard(bc_dir.clone());
    let mut shared_nbc: BTreeMap<String, PathBuf> = BTreeMap::new();

    let mut summaries = Vec::new();
    let mut raw_workloads_json = Vec::new();
    let mut artifact_hashes_json = Vec::new();

    for (w_idx, workload) in active_workloads.iter().enumerate() {
        let source_file = format!("{workload}.js");
        let source = workloads_dir.join(&source_file);
        if !source.exists() {
            return Err(io::Error::other(format!(
                "carga no encontrada: {}",
                source.display()
            )));
        }
        let source_hash = sha256_file(&source);
        let (base_input, cand_input, base_art_hash, cand_art_hash) = if mode == "bytecode" {
            let bi = compile_for_endpoint(
                &base_spec,
                engines,
                &vendor,
                &workloads_dir,
                &source_file,
                &bc_dir,
                &mut shared_nbc,
            )?;
            let ci = compile_for_endpoint(
                &cand_spec,
                engines,
                &vendor,
                &workloads_dir,
                &source_file,
                &bc_dir,
                &mut shared_nbc,
            )?;
            let bh = sha256_file(&bi);
            let ch = sha256_file(&ci);
            (bi, ci, bh, ch)
        } else {
            (
                source.clone(),
                source.clone(),
                source_hash.clone(),
                source_hash.clone(),
            )
        };
        let is_bc = mode == "bytecode";
        let base_argv = endpoint_argv(&base_spec, engines, &base_input, is_bc);
        let cand_argv = endpoint_argv(&cand_spec, engines, &cand_input, is_bc);
        let n_pairs = if *workload == "startup" {
            startup_pairs
        } else {
            pairs
        };
        let w_seed = seed ^ ((w_idx as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let schedule = build_schedule(n_pairs, w_seed);

        log(&format!(
            "paired {cand_label} vs {base_label} × {workload} ({mode}): {n_pairs} pares + {warmup} warmup (seed=0x{w_seed:016x})"
        ));

        let mut first_pair_ns = None;
        for w in 0..warmup {
            let b = measure::measure_once(&rss_shim, &base_argv, None)?;
            let c = measure::measure_once(&rss_shim, &cand_argv, None)?;
            if w == 0 {
                first_pair_ns = Some((b.wall_ns, c.wall_ns));
            }
        }

        let mut pair_samples = Vec::with_capacity(n_pairs);
        let mut expected_stdout: Option<String> = None;
        for (p_idx, &ord) in schedule.iter().enumerate() {
            let (b, c) = match ord {
                PairOrder::Ab => {
                    let b = measure::measure_once(&rss_shim, &base_argv, None)?;
                    let c = measure::measure_once(&rss_shim, &cand_argv, None)?;
                    (b, c)
                }
                PairOrder::Ba => {
                    let c = measure::measure_once(&rss_shim, &cand_argv, None)?;
                    let b = measure::measure_once(&rss_shim, &base_argv, None)?;
                    (b, c)
                }
            };
            if p_idx == 0 && first_pair_ns.is_none() {
                first_pair_ns = Some((b.wall_ns, c.wall_ns));
            }
            let invalid_reason = validate_pair(&b, &c, expected_stdout.as_deref());
            if invalid_reason.is_none() && expected_stdout.is_none() {
                expected_stdout = Some(b.stdout.clone());
            }
            pair_samples.push(PairSample {
                index: p_idx,
                order: ord,
                base_wall_ns: b.wall_ns,
                cand_wall_ns: c.wall_ns,
                base_maxrss_kib: b.maxrss_kib,
                cand_maxrss_kib: c.maxrss_kib,
                base_stdout: b.stdout,
                cand_stdout: c.stdout,
                valid: invalid_reason.is_none(),
                invalid_reason: invalid_reason.map(str::to_string),
            });
        }

        let summary = evaluate_pairs(
            workload,
            &pair_samples,
            first_pair_ns,
            bootstrap,
            bonferroni_m,
            margin,
            reg_margin,
            w_seed ^ 0x424f_4f54_5354_5241,
        );
        log(&format!(
            "  -> {workload}: valid={}/{} ratio={:.3}× IC95=[{:.3},{:.3}] IC{:.1}=[{:.3},{:.3}] verdict={}",
            summary.n_valid,
            summary.n_invalid,
            summary.wall_ratio,
            summary.wall_ci95.0,
            summary.wall_ci95.1,
            summary.bonferroni_pct,
            summary.wall_ci_bonf.0,
            summary.wall_ci_bonf.1,
            summary.verdict
        ));

        let pair_jsons: Vec<String> = pair_samples
            .iter()
            .map(|p| {
                let reason = match &p.invalid_reason {
                    Some(r) => format!("\"{}\"", json_escape(r)),
                    None => "null".to_string(),
                };
                format!(
                    "      {{\"i\": {}, \"order\": \"{}\", \"base_ns\": {}, \"cand_ns\": {}, \
                     \"base_rss_kib\": {}, \"cand_rss_kib\": {}, \"valid\": {}, \"invalid_reason\": {reason}}}",
                    p.index,
                    p.order.as_str(),
                    p.base_wall_ns,
                    p.cand_wall_ns,
                    p.base_maxrss_kib,
                    p.cand_maxrss_kib,
                    p.valid
                )
            })
            .collect();
        raw_workloads_json.push(format!(
            "    \"{}\": {{\n      \"seed\": \"0x{:016x}\",\n      \"pairs\": [\n{}\n      ]\n    }}",
            json_escape(workload),
            w_seed,
            pair_jsons.join(",\n")
        ));
        artifact_hashes_json.push(format!(
            "    \"{}\": {{\"source_sha256\": \"{}\", \"base_artifact_sha256\": \"{}\", \"cand_artifact_sha256\": \"{}\"}}",
            json_escape(workload),
            json_escape(&source_hash),
            json_escape(&base_art_hash),
            json_escape(&cand_art_hash)
        ));
        summaries.push(summary);
    }

    let stamp = env.timestamp.replace(['-', ':'], "");
    let tag = out_name
        .unwrap_or_else(|| format!("{}-vs-{}", cand_label, base_label))
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>();
    let out_dir = bench_dir()
        .join("results")
        .join(format!("{stamp}_paired_{tag}"));
    fs::create_dir_all(&out_dir)?;

    let base_sections = binary_sections(&base_bin)
        .map(|s| {
            format!(
                "{{\"text\": {}, \"data\": {}, \"bss\": {}}}",
                s.text, s.data, s.bss
            )
        })
        .unwrap_or_else(|| "null".to_string());
    let cand_sections = binary_sections(&cand_bin)
        .map(|s| {
            format!(
                "{{\"text\": {}, \"data\": {}, \"bss\": {}}}",
                s.text, s.data, s.bss
            )
        })
        .unwrap_or_else(|| "null".to_string());
    let base_libs: Vec<String> = linked_libs(&base_bin)
        .iter()
        .map(|l| format!("\"{}\"", json_escape(l)))
        .collect();
    let cand_libs: Vec<String> = linked_libs(&cand_bin)
        .iter()
        .map(|l| format!("\"{}\"", json_escape(l)))
        .collect();
    let toolchain_pairs: Vec<String> = env
        .toolchain
        .iter()
        .map(|(k, v)| format!("\"{}\": \"{}\"", json_escape(k), json_escape(v)))
        .collect();
    let env_json = format!(
        "{{\n  \"timestamp_utc\": \"{}\",\n  \"git_commit\": \"{}\",\n  \"workspace_dirty\": {dirty},\n  \
         \"suite\": \"{}\",\n  \"mode\": \"{}\",\n  \"seed\": \"0x{seed:016x}\",\n  \
         \"pairs\": {pairs},\n  \"startup_pairs\": {startup_pairs},\n  \"warmup\": {warmup},\n  \
         \"bootstrap\": {bootstrap},\n  \"bonferroni_m\": {bonferroni_m},\n  \
         \"margin\": {margin},\n  \"reg_margin\": {reg_margin},\n  \
         \"limits\": \"CARGO_BUILD_JOBS={}; RUST_TEST_THREADS={}; NEGU_LAB_JOBS={}\",\n  \
         \"host\": {{\"hostname\": \"{}\", \"os\": \"{}\", \"kernel\": \"{}\", \"machine\": \"{}\", \"cpu_model\": \"{}\", \"cpu_cores\": {}}},\n  \
         \"toolchain\": {{{}}},\n  \
         \"base\": {{\"spec\": \"{}\", \"binary\": \"{}\", \"tier\": \"{}\", \"sha256\": \"{}\", \"bytes\": {}, \"sections\": {base_sections}, \"linked_libs\": [{}]}},\n  \
         \"cand\": {{\"spec\": \"{}\", \"binary\": \"{}\", \"tier\": \"{}\", \"sha256\": \"{}\", \"bytes\": {}, \"sections\": {cand_sections}, \"linked_libs\": [{}]}},\n  \
         \"workloads\": {{\n{}\n  }}\n}}\n",
        json_escape(&utc_timestamp()),
        json_escape(&git_sha),
        json_escape(suite),
        json_escape(mode),
        std::env::var("CARGO_BUILD_JOBS").unwrap_or_default(),
        std::env::var("RUST_TEST_THREADS").unwrap_or_default(),
        std::env::var("NEGU_LAB_JOBS").unwrap_or_default(),
        json_escape(&env.hostname),
        json_escape(&env.os_desc),
        json_escape(&env.kernel),
        json_escape(&env.machine),
        json_escape(&env.cpu),
        env.cores,
        toolchain_pairs.join(", "),
        json_escape(&base_label),
        json_escape(&base_bin.to_string_lossy()),
        json_escape(base_spec.effective_tier("t1")),
        json_escape(&base_sha256),
        base_bin.metadata().map(|m| m.len()).unwrap_or(0),
        base_libs.join(", "),
        json_escape(&cand_label),
        json_escape(&cand_bin.to_string_lossy()),
        json_escape(cand_spec.effective_tier("t1")),
        json_escape(&cand_sha256),
        cand_bin.metadata().map(|m| m.len()).unwrap_or(0),
        cand_libs.join(", "),
        artifact_hashes_json.join(",\n")
    );
    fs::write(out_dir.join("environment.json"), env_json)?;
    fs::write(
        out_dir.join("paired_raw.json"),
        format!("{{\n{}\n}}\n", raw_workloads_json.join(",\n")),
    )?;

    let mut summary_entries = Vec::new();
    for s in &summaries {
        let reasons_json: Vec<String> = s
            .invalid_reasons
            .iter()
            .map(|(k, v)| format!("\"{}\": {v}", json_escape(k)))
            .collect();
        let stdout_json = match &s.stdout_ref {
            Some(txt) => format!("\"{}\"", json_escape(txt)),
            None => "null".to_string(),
        };
        let first_json = match s.first_pair_ns {
            Some((b, c)) => format!("[{b}, {c}]"),
            None => "null".to_string(),
        };
        summary_entries.push(format!(
            "    \"{}\": {{\"n_requested\": {}, \"n_valid\": {}, \"n_invalid\": {}, \
             \"invalid_reasons\": {{{}}}, \"has_output_error\": {}, \"stdout\": {stdout_json}, \
             {}, {}, {}, {}, \
             \"wall_ratio\": {}, \"wall_ci95\": [{}, {}], \"wall_ci_bonf\": [{}, {}], \"bonferroni_pct\": {:.3}, \
             \"rss_ratio\": {}, \"rss_ci95\": [{}, {}], \"first_pair_ns\": {first_json}, \"verdict\": \"{}\"}}",
            json_escape(&s.workload),
            s.n_requested,
            s.n_valid,
            s.n_invalid,
            reasons_json.join(", "),
            s.has_output_error,
            stats_json("base_wall_ns", &s.base_wall),
            stats_json("cand_wall_ns", &s.cand_wall),
            stats_json("base_rss_kib", &s.base_rss),
            stats_json("cand_rss_kib", &s.cand_rss),
            fmt_opt_f64(s.wall_ratio, 6),
            fmt_opt_f64(s.wall_ci95.0, 6),
            fmt_opt_f64(s.wall_ci95.1, 6),
            fmt_opt_f64(s.wall_ci_bonf.0, 6),
            fmt_opt_f64(s.wall_ci_bonf.1, 6),
            s.bonferroni_pct,
            fmt_opt_f64(s.rss_ratio, 6),
            fmt_opt_f64(s.rss_ci95.0, 6),
            fmt_opt_f64(s.rss_ci95.1, 6),
            json_escape(&s.verdict)
        ));
    }
    fs::write(
        out_dir.join("paired_summary.json"),
        format!("{{\n{}\n}}\n", summary_entries.join(",\n")),
    )?;

    let env_header = format!(
        "- Fecha UTC: {}\n- Commit: `{}` (dirty={dirty})\n- Host: {} ({} núcleos), {}, kernel {}\n\
         - Parámetros: suite `{suite}`, seed `0x{seed:016x}`, pairs `{pairs}` (startup `{startup_pairs}`), \
         warmup `{warmup}`, bootstrap `{bootstrap}`, bonferroni_m `{bonferroni_m}`, margin `{margin}`, reg_margin `{reg_margin}`",
        env.timestamp, git_sha, env.cpu, env.cores, env.os_desc, env.kernel
    );
    let md = render_paired_markdown(&env_header, &base_label, &cand_label, mode, &summaries);
    fs::write(out_dir.join("paired_report.md"), md)?;
    log(&format!("resultados emparejados en {}", out_dir.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_pair(i: usize, base_ns: u128, cand_ns: u128, out_b: &str, out_c: &str) -> PairSample {
        let base = Sample {
            wall_ns: base_ns,
            maxrss_kib: 4096,
            parent_maxrss_kib: 1024,
            exit_ok: true,
            stdout: out_b.to_string(),
            stdout_truncated: false,
            stdout_invalid_utf8: false,
            stderr_head: String::new(),
        };
        let cand = Sample {
            wall_ns: cand_ns,
            maxrss_kib: 4096,
            parent_maxrss_kib: 1024,
            exit_ok: true,
            stdout: out_c.to_string(),
            stdout_truncated: false,
            stdout_invalid_utf8: false,
            stderr_head: String::new(),
        };
        let reason = validate_pair(&base, &cand, None);
        PairSample {
            index: i,
            order: if i.is_multiple_of(2) {
                PairOrder::Ab
            } else {
                PairOrder::Ba
            },
            base_wall_ns: base.wall_ns,
            cand_wall_ns: cand.wall_ns,
            base_maxrss_kib: base.maxrss_kib,
            cand_maxrss_kib: cand.maxrss_kib,
            base_stdout: base.stdout,
            cand_stdout: cand.stdout,
            valid: reason.is_none(),
            invalid_reason: reason.map(str::to_string),
        }
    }

    #[test]
    fn paired_identical_data_not_confirmed() {
        let samples: Vec<PairSample> = (0..30)
            .map(|i| {
                mk_pair(
                    i,
                    10_000_000 + (i as u128 % 5) * 100_000,
                    10_000_000 + (i as u128 % 5) * 100_000,
                    "42",
                    "42",
                )
            })
            .collect();
        let s = evaluate_pairs("same", &samples, None, 2_000, 10, 0.05, 0.03, 123);
        assert_eq!(s.n_valid, 30);
        assert_eq!(s.n_invalid, 0);
        assert!((s.wall_ratio - 1.0).abs() < 1e-9);
        assert!(s.wall_ci95.0 <= 1.0 && s.wall_ci95.1 >= 1.0);
        assert_eq!(s.verdict, "inconclusive");
    }

    #[test]
    fn paired_known_speedup_confirmed() {
        let samples: Vec<PairSample> = (0..30)
            .map(|i| {
                let jitter = (i as u128 % 5) * 50_000;
                mk_pair(i, 10_000_000 + jitter, 8_000_000 + jitter, "42", "42")
            })
            .collect();
        let s = evaluate_pairs("fast", &samples, None, 4_000, 10, 0.05, 0.03, 999);
        assert_eq!(s.n_valid, 30);
        assert_eq!(s.n_invalid, 0);
        assert!((s.wall_ratio - 0.8).abs() < 0.01);
        assert!(s.wall_ci95.1 < 1.0);
        assert!(s.wall_ci_bonf.1 < 1.0);
        assert!((s.bonferroni_pct - 99.5).abs() < 1e-6);
        assert_eq!(s.verdict, "confirmed_simultaneous");
    }

    #[test]
    fn paired_mismatched_output_marked_invalid() {
        let mut samples: Vec<PairSample> = (0..30)
            .map(|i| mk_pair(i, 10_000_000, 7_000_000, "42", "42"))
            .collect();
        samples[5] = mk_pair(5, 10_000_000, 7_000_000, "42", "43");
        let s = evaluate_pairs("bad", &samples, None, 1_000, 10, 0.05, 0.03, 7);
        assert_eq!(s.n_valid, 29);
        assert_eq!(s.n_invalid, 1);
        assert!(s.has_output_error);
        assert_eq!(s.invalid_reasons.get("stdout_mismatch"), Some(&1));
        assert_eq!(s.verdict, "invalid");
    }

    #[test]
    fn paired_incomplete_pair_recorded_and_excluded() {
        let mut samples: Vec<PairSample> = (0..30)
            .map(|i| mk_pair(i, 10_000_000, 7_000_000, "42", "42"))
            .collect();
        samples[3].valid = false;
        samples[3].invalid_reason = Some("cand_failed".to_string());
        let s = evaluate_pairs("inc", &samples, None, 1_000, 10, 0.05, 0.03, 17);
        assert_eq!(s.n_requested, 30);
        assert_eq!(s.n_valid, 29);
        assert_eq!(s.n_invalid, 1);
        assert!(!s.has_output_error);
        assert_eq!(s.invalid_reasons.get("cand_failed"), Some(&1));
        assert_ne!(s.verdict, "confirmed_improvement");
        assert_ne!(s.verdict, "confirmed_simultaneous");
    }

    #[test]
    fn paired_schedule_is_balanced_and_seed_deterministic() {
        let s1 = build_schedule(30, 42);
        let s2 = build_schedule(30, 42);
        let s3 = build_schedule(30, 43);
        assert_eq!(s1, s2);
        assert_ne!(s1, s3);
        assert_eq!(s1.iter().filter(|&&o| o == PairOrder::Ab).count(), 15);
        assert_eq!(s1.iter().filter(|&&o| o == PairOrder::Ba).count(), 15);

        let odd = build_schedule(31, 42);
        assert_eq!(odd.iter().filter(|&&o| o == PairOrder::Ab).count(), 15);
        assert_eq!(odd.iter().filter(|&&o| o == PairOrder::Ba).count(), 16);
    }
}
