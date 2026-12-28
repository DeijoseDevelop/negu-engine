#![cfg(feature = "compiler")]

use negu_engine::{Engine, decode_and_verify};

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

#[test]
fn deterministic_fuzz_smoke_parser_verifier_and_eval_gc() {
    let mut rng = XorShift64(0x9e37_79b9_7f4a_7c15);
    let tokens = [
        "var",
        "let",
        "const",
        "class",
        "#x",
        "async",
        "function*",
        "yield",
        "await",
        "try",
        "catch",
        "finally",
        "throw",
        "return",
        "for",
        "of",
        "in",
        "new",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        ";",
        ",",
        ".",
        "+",
        "-",
        "*",
        "/",
        "%",
        "=>",
        "?",
        ":",
        "0",
        "1n",
        "\"a\"",
        "/a/g",
        "null",
        "true",
        "this",
        "eval",
        "Promise",
        "WeakRef",
    ];

    let engine = Engine::builder()
        .instruction_budget(20_000)
        .heap_limit(1024 * 1024)
        .stack_limit(48)
        .build();

    // 1. Parser + verificador + ejecución + GC sobre programas sintéticos aleatorios.
    for _ in 0..200 {
        let len = (rng.next() as usize % 20) + 1;
        let mut src = String::new();
        for _ in 0..len {
            src.push_str(tokens[rng.next() as usize % tokens.len()]);
            src.push(' ');
        }
        if let Ok(mut ctx) = engine.create_context() {
            let _ = engine.eval_in(&mut ctx, &src);
            let _ = ctx.collect_garbage();
        }
    }

    // 2. Verificador `.nbc` sobre mutaciones binarias de un módulo válido.
    let base = engine.compile_to_nbc("let x = 1; x + 2;").unwrap();
    let mut scratch = vec![0u8; negu_engine::required_verify_scratch(&base).unwrap()];
    assert!(negu_engine::verify_borrowed(&base, &mut scratch).is_ok());
    for _ in 0..300 {
        let mut buf = base.clone();
        let flips = (rng.next() as usize % 6) + 1;
        for _ in 0..flips {
            let pos = rng.next() as usize % buf.len();
            buf[pos] ^= (rng.next() as u8).max(1);
        }
        let owned = decode_and_verify(&buf);
        let borrowed = negu_engine::verify_borrowed(&buf, &mut scratch).map(|_| ());
        if let Err(e) = owned {
            assert_eq!(borrowed.err(), Some(e));
        } else {
            assert!(borrowed.is_ok());
        }
    }
}
