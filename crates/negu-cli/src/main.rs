use std::cell::Cell;
use std::rc::Rc;
use std::{env, fs, path::PathBuf, process::ExitCode};

use negu_engine::{Engine, Error, NBC_MAGIC, Value, disassemble};

const USAGE: &str = "\
Uso:
  negu run <archivo.js|archivo.nbc>
  negu build <archivo.js> --target bytecode [-o <salida.nbc>]
  negu inspect <archivo.nbc>
  negu --help | --version";

fn format_number(number: f64) -> String {
    if number.is_nan() {
        "NaN".to_string()
    } else if number.is_infinite() {
        if number.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        }
    } else if number == 0.0 {
        "0".to_string()
    } else {
        number.to_string()
    }
}

fn format_error(err: Error) -> String {
    match err {
        Error::SyntaxError(msg) => msg,
        Error::VerifyError(e) => format!("Bytecode .nbc inválido: {e:?}"),
        Error::BudgetExceeded => "Presupuesto de instrucciones agotado.".into(),
        Error::StackOverflow => "RangeError: desbordamiento de pila de llamadas.".into(),
        Error::Interrupted => "Ejecución interrumpida por el host.".into(),
        Error::JobQueueFull => "Cola de trabajos llena.".into(),
        Error::ModuleLimitExceeded => "Límite de módulos por contexto excedido.".into(),
        Error::TypeError => "TypeError: error de tipo en tiempo de ejecución.".into(),
        Error::InvalidBytecode => "Bytecode inválido.".into(),
        Error::OutOfMemory => "Memoria del heap agotada.".into(),
        Error::UncaughtException {
            name,
            message,
            stack,
        } => {
            if stack.is_empty() {
                format!("{name}: {message}")
            } else {
                format!("{name}: {message}\n{stack}")
            }
        }
    }
}

fn run_file(path: PathBuf) -> Result<(), String> {
    let bytes = fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let engine = Engine::builder().instruction_budget(500_000_000).build();
    let mut ctx = engine.create_context().map_err(format_error)?;

    // Inyección explícita de la capacidad `print` desde el host CLI (§1, §20).
    let printed = Rc::new(Cell::new(false));
    let printed_flag = Rc::clone(&printed);
    Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            printed_flag.set(true);
            for (i, &arg) in args.iter().enumerate() {
                if i > 0 {
                    print!(" ");
                }
                print!("{}", ctx.format_value(arg));
            }
            println!();
            Ok(Value::UNDEFINED)
        }),
    )
    .map_err(format_error)?;

    let is_nbc = bytes.starts_with(&NBC_MAGIC)
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("nbc"));

    let value = if is_nbc {
        let module = engine.load_nbc(&bytes).map_err(format_error)?;
        engine.run_module(&mut ctx, module).map_err(format_error)?
    } else {
        let source =
            String::from_utf8(bytes).map_err(|e| format!("{path:?}: UTF-8 inválido: {e}"))?;
        engine.eval_in(&mut ctx, &source).map_err(format_error)?
    };

    if !printed.get() && !value.is_undefined() {
        if let Some(n) = value.as_number() {
            println!("{}", format_number(n));
        } else {
            println!("{}", ctx.format_value(value));
        }
    }
    Ok(())
}

fn build_bytecode(input: PathBuf, output: Option<PathBuf>) -> Result<(), String> {
    let source = fs::read_to_string(&input).map_err(|e| format!("{input:?}: {e}"))?;
    let engine = Engine::builder().build();
    let nbc = engine.compile_to_nbc(&source).map_err(format_error)?;
    // Garantía de que solo emitimos `.nbc` verificado.
    let _ = engine.load_nbc(&nbc).map_err(format_error)?;
    let out_path = output.unwrap_or_else(|| input.with_extension("nbc"));
    fs::write(&out_path, &nbc).map_err(|e| format!("{out_path:?}: {e}"))?;
    Ok(())
}

fn inspect_nbc(path: PathBuf) -> Result<(), String> {
    let bytes = fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let engine = Engine::builder().build();
    let module = engine.load_nbc(&bytes).map_err(format_error)?;
    print!("{}", disassemble(&module));
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match refs.as_slice() {
        ["--help"] => println!("{USAGE}"),
        ["--version"] => println!("negu {}", env!("CARGO_PKG_VERSION")),
        ["run", path] => run_file(PathBuf::from(path))?,
        ["build", path, "--target", "bytecode"] => build_bytecode(PathBuf::from(path), None)?,
        ["build", path, "--target", "bytecode", "-o", out] => {
            build_bytecode(PathBuf::from(path), Some(PathBuf::from(out)))?
        }
        ["inspect", path] => inspect_nbc(PathBuf::from(path))?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("negu: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_special_ieee754_values_like_ecmascript() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(f64::INFINITY), "Infinity");
        assert_eq!(format_number(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(format_number(f64::NAN), "NaN");
    }
}
