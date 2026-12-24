use std::{env, fs, process::ExitCode};

use negu_engine::{Engine, Error, Value};

const USAGE: &str = "Uso: negu run <archivo.js>";

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--help" => println!("{USAGE}"),
        [flag] if flag == "--version" => println!("negu {}", env!("CARGO_PKG_VERSION")),
        [command, path] if command == "run" => {
            let source = fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
            let Value::Number(number) =
                Engine::new(10_000_000).eval(&source).map_err(|e| match e {
                    Error::UnsupportedSyntax => {
                        "Se esperaba un entero decimal sin signo o una suma de enteros sin signo."
                    }
                    Error::BudgetExceeded => "Presupuesto de instrucciones agotado.",
                })?;
            println!("{number}");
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
