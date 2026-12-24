use std::{env, fs, process::ExitCode};

use negu_engine::{Engine, Error};

const USAGE: &str = "Uso: negu run <archivo.js>";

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

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--help" => println!("{USAGE}"),
        [flag] if flag == "--version" => println!("negu {}", env!("CARGO_PKG_VERSION")),
        [command, path] if command == "run" => {
            let source = fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
            let value = Engine::new(10_000_000).eval(&source).map_err(|e| match e {
                Error::UnsupportedSyntax => {
                    "Se esperaba un entero decimal sin signo o una suma de enteros sin signo."
                }
                Error::BudgetExceeded => "Presupuesto de instrucciones agotado.",
                Error::TypeError => "Error de tipo en tiempo de ejecución.",
                Error::InvalidBytecode => "Bytecode inválido.",
                Error::OutOfMemory => "Memoria del heap agotada.",
            })?;
            let number = value
                .as_number()
                .ok_or_else(|| "Resultado no numérico inesperado.".to_string())?;
            println!("{}", format_number(number));
        }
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
