//! Analizador del subconjunto mínimo de TOML que usa engines.toml:
//! secciones `[engines.<nombre>]`, cadenas y listas de cadenas.
//! Se mantiene deliberadamente estricto para no arrastrar serde/toml al
//! workspace (ADR-0002 / ADR-0004): ante sintaxis desconocida, duplicados o
//! nombres inválidos, falla con línea exacta.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::{fmt, fs, io};

#[derive(Clone, Debug, Default)]
pub struct Engine {
    pub family: String,
    pub repo: String,
    pub reference: String,
    pub ref_type: String,
    pub build: String,
    pub binary: String,
    pub capabilities: Vec<String>,
    pub extra_measure_files: Vec<String>,
    pub run_args: Vec<String>,
    pub compile_bin: String,
    pub compile_args: Vec<String>,
    pub run_bc_bin: String,
    pub run_bc_args: Vec<String>,
    pub bc_ext: String,
    pub license: String,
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

fn valid_engine_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_quoted_prefix(line: usize, raw: &str) -> Result<(String, &str), ManifestError> {
    let raw = raw.trim_start();
    let Some(rest) = raw.strip_prefix('"') else {
        return Err(error(
            line,
            format!("se esperaba cadena entre comillas: {raw}"),
        ));
    };
    let mut out = String::new();
    let mut chars = rest.char_indices();
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '\\' => {
                let Some((_, esc)) = chars.next() else {
                    return Err(error(line, "escape incompleto en cadena"));
                };
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => {
                        return Err(error(line, format!("escape no soportado: \\{other}")));
                    }
                }
            }
            '"' => return Ok((out, &rest[idx + 1..])),
            c => out.push(c),
        }
    }
    Err(error(line, "cadena sin comilla de cierre"))
}

fn parse_string(line: usize, raw: &str) -> Result<String, ManifestError> {
    let (value, rest) = parse_quoted_prefix(line, raw)?;
    if !rest.trim().is_empty() {
        return Err(error(
            line,
            format!("contenido inesperado tras cadena: {rest}"),
        ));
    }
    Ok(value)
}

fn parse_array(line: usize, raw: &str) -> Result<Vec<String>, ManifestError> {
    let raw = raw.trim();
    let Some(mut rest) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Err(error(line, format!("se esperaba lista: {raw}")));
    };
    let mut items = Vec::new();
    rest = rest.trim();
    if rest.is_empty() {
        return Ok(items);
    }
    loop {
        let (item, after) = parse_quoted_prefix(line, rest)?;
        items.push(item);
        let after = after.trim_start();
        if after.is_empty() {
            return Ok(items);
        }
        let Some(next) = after.strip_prefix(',') else {
            return Err(error(line, format!("se esperaba ',' en lista: {after}")));
        };
        rest = next.trim_start();
        if rest.is_empty() {
            return Ok(items);
        }
    }
}

pub fn parse(text: &str) -> io::Result<BTreeMap<String, Engine>> {
    let mut engines: BTreeMap<String, Engine> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut seen_keys: BTreeSet<String> = BTreeSet::new();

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
            if !valid_engine_name(name) {
                return Err(error(line_no, format!("nombre de motor inválido: {name}")).into());
            }
            if engines.contains_key(name) {
                return Err(error(line_no, format!("sección duplicada: {name}")).into());
            }
            current = Some(name.to_string());
            seen_keys.clear();
            engines.insert(name.to_string(), Engine::default());
            continue;
        }
        let engine_name = current
            .clone()
            .ok_or_else(|| error(line_no, "clave fuera de sección"))?;
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| error(line_no, format!("se esperaba clave = valor: {line}")))?;
        let key = key.trim();
        let value = value.trim();
        if !seen_keys.insert(key.to_string()) {
            return Err(error(line_no, format!("clave duplicada: {key}")).into());
        }
        let engine = engines
            .get_mut(&engine_name)
            .expect("sección recién creada");
        match key {
            "family" => engine.family = parse_string(line_no, value)?,
            "repo" => engine.repo = parse_string(line_no, value)?,
            "ref" => engine.reference = parse_string(line_no, value)?,
            "ref_type" => engine.ref_type = parse_string(line_no, value)?,
            "build" => engine.build = parse_string(line_no, value)?,
            "binary" => engine.binary = parse_string(line_no, value)?,
            "capabilities" => engine.capabilities = parse_array(line_no, value)?,
            "extra_measure_files" => engine.extra_measure_files = parse_array(line_no, value)?,
            "run_args" => engine.run_args = parse_array(line_no, value)?,
            "compile_bin" => engine.compile_bin = parse_string(line_no, value)?,
            "compile_args" => engine.compile_args = parse_array(line_no, value)?,
            "run_bc_bin" => engine.run_bc_bin = parse_string(line_no, value)?,
            "run_bc_args" => engine.run_bc_args = parse_array(line_no, value)?,
            "bc_ext" => engine.bc_ext = parse_string(line_no, value)?,
            "license" => engine.license = parse_string(line_no, value)?,
            other => return Err(error(line_no, format!("clave desconocida: {other}")).into()),
        }
    }
    Ok(engines)
}

pub fn load(path: &Path) -> io::Result<BTreeMap<String, Engine>> {
    let text = fs::read_to_string(path)?;
    parse(&text)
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
        assert!(
            qjs.extra_measure_files
                .contains(&"build/qjs-bcrun".to_string())
        );
        assert!(
            qjs.extra_measure_files
                .contains(&"build/libqjs-libc.a".to_string())
        );
        let hermes = &engines["hermes"];
        assert!(hermes.has_bytecode_pipeline());
        assert_eq!(hermes.bc_ext, "hbc");
        assert!(!hermes.compile_bin.is_empty());
        assert!(hermes.compile_args.iter().any(|a| a.contains("{out}")));
        assert!(hermes.compile_args.iter().any(|a| a.contains("{src}")));
        assert!(!qjs.run_bc_bin.is_empty());
        assert_eq!(engines["mquickjs"].run_args, vec!["--memory-limit", "64M"]);
        assert!(engines["mquickjs"].run_bc_args.contains(&"-b".to_string()));
        assert_eq!(engines["negu"].build, "cargo");
    }

    #[test]
    fn parses_escaped_strings_and_commas_in_arrays() {
        let input = r#"
[engines.demo_1]
family = "a\"b # no comentario" # comentario real
run_args = ["--opt=1,2", "x\\y", ]
"#;
        let engines = parse(input).expect("debe parsear escapes y comas");
        let demo = &engines["demo_1"];
        assert_eq!(demo.family, "a\"b # no comentario");
        assert_eq!(demo.run_args, vec!["--opt=1,2", "x\\y"]);
    }

    #[test]
    fn rejects_duplicates_unknown_keys_and_bad_names() {
        assert!(parse("[engines.a]\nfamily = \"x\"\n[engines.a]\n").is_err());
        assert!(parse("[engines.a]\nfamily = \"x\"\nfamily = \"y\"\n").is_err());
        assert!(parse("[engines.a/b]\nfamily = \"x\"\n").is_err());
        assert!(parse("[engines.a]\nunknown = \"x\"\n").is_err());
        assert!(parse("[engines.a]\nrun_args = [\"ok\" \"falta-coma\"]\n").is_err());
    }
}
