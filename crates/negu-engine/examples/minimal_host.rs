//! Host mínimo idéntico para medir costes marginales por feature (B4).
//! Compila con y sin `compiler`, `nano`, `full`, `intl`, `fixed-handles` y `aot-hooks`.

use negu_engine::{Engine, Value};
use std::{cell::Cell, env, fs, rc::Rc};

fn main() -> Result<(), String> {
    let path = env::args_os()
        .nth(1)
        .ok_or("uso: minimal_host archivo.nbc")?;
    let bytes = fs::read(path).map_err(|e| format!("Error de lectura: {e}"))?;
    let printed = Rc::new(Cell::new(false));
    let flag = Rc::clone(&printed);
    let print_cb = Engine::make_host_callback(move |ctx, _, args| {
        flag.set(true);
        for (i, &arg) in args.iter().enumerate() {
            if i > 0 {
                print!(" ");
            }
            print!("{}", ctx.format_value(arg));
        }
        println!();
        Ok(Value::UNDEFINED)
    });

    #[cfg(feature = "nano")]
    {
        use std::sync::Arc;
        let mut nano = negu_engine::Nano::new(500_000_000, Default::default())
            .map_err(|e| format!("{e:?}"))?;
        nano.register_native("print", 1, print_cb)
            .map_err(|e| format!("{e:?}"))?;
        let res = nano
            .run(Arc::from(bytes))
            .map_err(|e| format!("Error en Nano: {e:?}"))?;
        if !printed.get() && !res.is_undefined() {
            println!("{}", nano.format_value(res));
        }
        Ok(())
    }

    #[cfg(not(feature = "nano"))]
    {
        let engine = Engine::new(500_000_000);
        let module = engine
            .load_nbc_arc(std::sync::Arc::from(bytes))
            .map_err(|e| format!("{e:?}"))?;
        let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
        Engine::register_native(&mut ctx, "print", 1, print_cb).map_err(|e| format!("{e:?}"))?;
        let res = engine
            .run_module(&mut ctx, module)
            .map_err(|e| format!("Error en Engine: {e:?}"))?;
        let _ = engine
            .poll_jobs(&mut ctx, 65_536)
            .map_err(|e| format!("Error en poll_jobs: {e:?}"))?;
        if !printed.get() && !res.is_undefined() {
            println!("{}", ctx.format_value(res));
        }
        Ok(())
    }
}
