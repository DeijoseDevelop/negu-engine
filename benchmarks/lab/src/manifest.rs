//! Analizador del subconjunto mínimo de TOML que usa engines.toml:
//! secciones `[engines.<nombre>]`, cadenas, booleanos y listas de cadenas.
//! Se mantiene deliberadamente estricto para no arrastrar serde/toml al
//! workspace (ADR-0002): ante sintaxis desconocida, falla con línea exacta.

use std::collections::BTreeMap;
use std::path::Path;
use std::{fmt, fs, io};

#[derive(Debug, Default)]
pub struct Engine {
    pub family: String,
    pub repo: String,
    pub reference: String,
    pub ref_type: String,
    pub build: String,
    pub binary: String,
    pub capabilities: Vec<String>,
    pub extra_measure_files: Vec<String>,
    pub compile_bin: String,
    pub compile_args: Vec<String>,
    pub run_bc_bin: String,
    pub run_bc_args: Vec<String>,
    pub bc_ext: String,
}

impl Engine {
    pub fn has_bytecode_pipeline(&self) -> bool {
        !self.compile_bin.is_empty() && !self.bc_ext.is_empty()
    }
}

#[derive(Debug)]
pub struct ManifestError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "engines.toml línea {}: {}", self.line, self.message)
    }
}

impl From<ManifestError> for io::Error {
    fn from(err: ManifestError) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, err.to_string())
    }
}

fn error(line: usize, message: impl Into<String>) -> ManifestError {
    ManifestError {
        line,
        message: message.into(),
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_string(line: usize, raw: &str) -> Result<String, ManifestError> {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        Ok(raw[1..raw.len() - 1].to_string())
    } else {
        Err(error(
            line,
            format!("se esperaba cadena entre comillas: {raw}"),
        ))
    }
}

fn parse_array(line: usize, raw: &str) -> Result<Vec<String>, ManifestError> {
    let raw = raw.trim();
    if !raw.starts_with('[') || !raw.ends_with(']') {
        return Err(error(line, format!("se esperaba lista: {raw}")));
    }
    let inner = raw[1..raw.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    inner
        .split(',')
        .map(|item| parse_string(line, item))
        .collect()
}

pub fn load(path: &Path) -> io::Result<BTreeMap<String, Engine>> {
    let text = fs::read_to_string(path)?;
    let mut engines: BTreeMap<String, Engine> = BTreeMap::new();
    let mut current: Option<String> = None;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let name = line
                .strip_prefix("[engines.")
                .and_then(|rest| rest.strip_suffix(']'))
                .ok_or_else(|| error(line_no, format!("sección desconocida: {line}")))?;
            current = Some(name.to_string());
            engines.insert(name.to_string(), Engine::default());
            continue;
        }
        let engine_name = current
            .clone()
            .ok_or_else(|| error(line_no, "clave fuera de sección"))?;
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| error(line_no, format!("se esperaba clave = valor: {line}")))?;
        let engine = engines
            .get_mut(&engine_name)
            .expect("sección recién creada");
        let key = key.trim();
        let value = value.trim();
        match key {
            "family" => engine.family = parse_string(line_no, value)?,
            "repo" => engine.repo = parse_string(line_no, value)?,
            "ref" => engine.reference = parse_string(line_no, value)?,
            "ref_type" => engine.ref_type = parse_string(line_no, value)?,
            "build" => engine.build = parse_string(line_no, value)?,
            "binary" => engine.binary = parse_string(line_no, value)?,
            "capabilities" => engine.capabilities = parse_array(line_no, value)?,
            "extra_measure_files" => engine.extra_measure_files = parse_array(line_no, value)?,
            "compile_bin" => engine.compile_bin = parse_string(line_no, value)?,
            "compile_args" => engine.compile_args = parse_array(line_no, value)?,
            "run_bc_bin" => engine.run_bc_bin = parse_string(line_no, value)?,
            "run_bc_args" => engine.run_bc_args = parse_array(line_no, value)?,
            "bc_ext" => engine.bc_ext = parse_string(line_no, value)?,
            other => return Err(error(line_no, format!("clave desconocida: {other}")).into()),
        }
    }
    Ok(engines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_project_manifest() {
        let engines = load(Path::new("../engines.toml")).expect("engines.toml válido");
        let qjs = &engines["quickjs-ng"];
        assert_eq!(qjs.reference, "v0.19.0");
        assert_eq!(qjs.ref_type, "tag");
        assert!(qjs.capabilities.contains(&"print".to_string()));
        let hermes = &engines["hermes"];
        assert!(hermes.has_bytecode_pipeline());
        assert_eq!(hermes.bc_ext, "hbc");
        assert!(!hermes.compile_bin.is_empty());
        assert!(hermes.compile_args.iter().any(|a| a.contains("{out}")));
        assert!(hermes.compile_args.iter().any(|a| a.contains("{src}")));
        assert!(!engines["quickjs-ng"].run_bc_bin.is_empty());
        assert!(!engines["mquickjs"].run_bc_args.is_empty());
        assert_eq!(engines["negu"].build, "cargo");
    }
}
