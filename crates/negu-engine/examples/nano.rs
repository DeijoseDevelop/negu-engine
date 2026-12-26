//! Host mínimo para medir Nano con bytecode compilado fuera del proceso.
use negu_engine::{Engine, Nano, Value};
use std::{cell::Cell, env, fs, rc::Rc, sync::Arc};

fn main() -> Result<(), String> {
    let path = env::args_os().nth(1).ok_or("uso: nano archivo.nbc")?;
    let bytes = fs::read(path).map_err(|e| format!("Error de lectura: {e}"))?;
    let mut nano = Nano::new(500_000_000, Default::default()).map_err(|e| format!("{e:?}"))?;
    let printed = Rc::new(Cell::new(false));
    let flag = Rc::clone(&printed);
    nano.register_native(
        "print",
        1,
        Engine::make_host_callback(move |ctx, _, args| {
            flag.set(true);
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
    .map_err(|e| format!("{e:?}"))?;
    let result = nano
        .run(Arc::from(bytes))
        .map_err(|e| format!("Error al ejecutar en Nano: {e:?}"))?;
    if !printed.get() && !result.is_undefined() {
        println!("{}", nano.format_value(result));
    }
    Ok(())
}
