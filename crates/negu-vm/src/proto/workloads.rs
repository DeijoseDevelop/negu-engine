//! Cargas equivalentes a las de Fase 0 expresadas en el IR común.

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::ir::{BinOp, Expr, IrFunction, IrModule, Stmt, bin};

/// `arithmetic-loop.js`: 10M iteraciones → `20000000`.
pub fn arithmetic_loop() -> IrModule {
    // locals: 0 = acc, 1 = i
    let body = vec![
        Stmt::SetLocal(0, Expr::ConstI32(0)),
        Stmt::SetLocal(1, Expr::ConstI32(0)),
        Stmt::While {
            cond: bin(BinOp::Lt, Expr::Local(1), Expr::ConstI32(10_000_000)),
            body: vec![
                Stmt::SetLocal(
                    0,
                    bin(
                        BinOp::Add,
                        Expr::Local(0),
                        bin(
                            BinOp::Rem,
                            bin(
                                BinOp::Add,
                                bin(BinOp::Mul, Expr::Local(1), Expr::ConstI32(3)),
                                Expr::ConstI32(7),
                            ),
                            Expr::ConstI32(5),
                        ),
                    ),
                ),
                Stmt::SetLocal(1, bin(BinOp::Add, Expr::Local(1), Expr::ConstI32(1))),
            ],
        },
        Stmt::Return(Expr::Local(0)),
    ];
    IrModule {
        functions: vec![IrFunction {
            param_count: 0,
            local_count: 2,
            boxed_locals: vec![],
            upvalue_count: 0,
            body,
        }],
        entry: 0,
    }
}

/// `fibonacci.js`: `fib(28)` → `317811`.
pub fn fibonacci() -> IrModule {
    let fib = IrFunction {
        param_count: 1,
        local_count: 1,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![
            Stmt::If {
                cond: bin(BinOp::Lt, Expr::Local(0), Expr::ConstI32(2)),
                then_body: vec![Stmt::Return(Expr::Local(0))],
                else_body: vec![],
            },
            Stmt::Return(bin(
                BinOp::Add,
                Expr::Call {
                    func: 1,
                    args: vec![bin(BinOp::Sub, Expr::Local(0), Expr::ConstI32(1))],
                },
                Expr::Call {
                    func: 1,
                    args: vec![bin(BinOp::Sub, Expr::Local(0), Expr::ConstI32(2))],
                },
            )),
        ],
    };
    let main = IrFunction {
        param_count: 0,
        local_count: 0,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![Stmt::Return(Expr::Call {
            func: 1,
            args: vec![Expr::ConstI32(28)],
        })],
    };
    IrModule {
        functions: vec![main, fib],
        entry: 0,
    }
}

/// `closures.js`: 1000 contadores × 500 rondas → `3001579`.
pub fn closures() -> IrModule {
    // func 2: closure cuerpo () { value += step; return value; }
    // upvalues: 0 = value, 1 = step
    let clo_fn = IrFunction {
        param_count: 0,
        local_count: 0,
        boxed_locals: vec![],
        upvalue_count: 2,
        body: vec![
            Stmt::SetUpval(0, bin(BinOp::Add, Expr::Upval(0), Expr::Upval(1))),
            Stmt::Return(Expr::Upval(0)),
        ],
    };
    // func 1: counter(step) { var value = 0; return closure(value, step); }
    let counter_fn = IrFunction {
        param_count: 1,
        local_count: 2,
        boxed_locals: vec![0, 1], // local 0 = step, local 1 = value
        upvalue_count: 0,
        body: vec![
            Stmt::SetLocal(1, Expr::ConstI32(0)),
            Stmt::Return(Expr::MakeClosure {
                func: 2,
                captures: vec![1, 0], // upval 0 = value, upval 1 = step
            }),
        ],
    };
    // func 0: main
    // locals: 0 = counters, 1 = i, 2 = checksum, 3 = round, 4 = c
    let main = IrFunction {
        param_count: 0,
        local_count: 5,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![
            Stmt::SetLocal(0, Expr::NewArray),
            Stmt::SetLocal(1, Expr::ConstI32(0)),
            Stmt::While {
                cond: bin(BinOp::Lt, Expr::Local(1), Expr::ConstI32(1000)),
                body: vec![
                    Stmt::ArrayPush {
                        arr: 0,
                        val: Expr::Call {
                            func: 1,
                            args: vec![bin(
                                BinOp::Add,
                                bin(BinOp::Rem, Expr::Local(1), Expr::ConstI32(7)),
                                Expr::ConstI32(1),
                            )],
                        },
                    },
                    Stmt::SetLocal(1, bin(BinOp::Add, Expr::Local(1), Expr::ConstI32(1))),
                ],
            },
            Stmt::SetLocal(2, Expr::ConstI32(0)),
            Stmt::SetLocal(3, Expr::ConstI32(0)),
            Stmt::While {
                cond: bin(BinOp::Lt, Expr::Local(3), Expr::ConstI32(500)),
                body: vec![
                    Stmt::SetLocal(4, Expr::ConstI32(0)),
                    Stmt::While {
                        cond: bin(
                            BinOp::Lt,
                            Expr::Local(4),
                            Expr::ArrayLen(Box::new(Expr::Local(0))),
                        ),
                        body: vec![
                            Stmt::SetLocal(
                                2,
                                bin(
                                    BinOp::Add,
                                    Expr::Local(2),
                                    bin(
                                        BinOp::Rem,
                                        Expr::CallValue {
                                            callee: Box::new(Expr::ArrayGet {
                                                arr: Box::new(Expr::Local(0)),
                                                idx: Box::new(Expr::Local(4)),
                                            }),
                                            args: vec![],
                                        },
                                        Expr::ConstI32(13),
                                    ),
                                ),
                            ),
                            Stmt::SetLocal(4, bin(BinOp::Add, Expr::Local(4), Expr::ConstI32(1))),
                        ],
                    },
                    Stmt::SetLocal(3, bin(BinOp::Add, Expr::Local(3), Expr::ConstI32(1))),
                ],
            },
            Stmt::Return(Expr::Local(2)),
        ],
    };
    IrModule {
        functions: vec![main, counter_fn, clo_fn],
        entry: 0,
    }
}

/// `object-shapes.js`: 200k `{x, y, z}`, checksum `997796927` (`997796927:200000`).
pub fn object_shapes() -> IrModule {
    // locals: 0 = objects, 1 = i, 2 = checksum, 3 = o
    let main = IrFunction {
        param_count: 0,
        local_count: 4,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![
            Stmt::SetLocal(0, Expr::NewArray),
            Stmt::SetLocal(1, Expr::ConstI32(0)),
            Stmt::While {
                cond: bin(BinOp::Lt, Expr::Local(1), Expr::ConstI32(200_000)),
                body: vec![
                    Stmt::ArrayPush {
                        arr: 0,
                        val: Expr::NewObj3([
                            Box::new(Expr::Local(1)),
                            Box::new(bin(BinOp::Mul, Expr::Local(1), Expr::ConstI32(2))),
                            Box::new(bin(BinOp::Mul, Expr::Local(1), Expr::ConstI32(3))),
                        ]),
                    },
                    Stmt::SetLocal(1, bin(BinOp::Add, Expr::Local(1), Expr::ConstI32(1))),
                ],
            },
            Stmt::SetLocal(2, Expr::ConstI32(0)),
            Stmt::SetLocal(1, Expr::ConstI32(0)),
            Stmt::While {
                cond: bin(
                    BinOp::Lt,
                    Expr::Local(1),
                    Expr::ArrayLen(Box::new(Expr::Local(0))),
                ),
                body: vec![
                    Stmt::SetLocal(
                        3,
                        Expr::ArrayGet {
                            arr: Box::new(Expr::Local(0)),
                            idx: Box::new(Expr::Local(1)),
                        },
                    ),
                    Stmt::SetLocal(
                        2,
                        bin(
                            BinOp::Rem,
                            bin(
                                BinOp::Add,
                                bin(
                                    BinOp::Add,
                                    bin(
                                        BinOp::Add,
                                        Expr::Local(2),
                                        Expr::GetField {
                                            obj: Box::new(Expr::Local(3)),
                                            slot: 0,
                                        },
                                    ),
                                    bin(
                                        BinOp::Mul,
                                        Expr::GetField {
                                            obj: Box::new(Expr::Local(3)),
                                            slot: 1,
                                        },
                                        Expr::ConstI32(3),
                                    ),
                                ),
                                bin(
                                    BinOp::Mul,
                                    Expr::GetField {
                                        obj: Box::new(Expr::Local(3)),
                                        slot: 2,
                                    },
                                    Expr::ConstI32(5),
                                ),
                            ),
                            Expr::ConstI32(1_000_000_007),
                        ),
                    ),
                    Stmt::SetLocal(1, bin(BinOp::Add, Expr::Local(1), Expr::ConstI32(1))),
                ],
            },
            Stmt::Return(Expr::Local(2)),
        ],
    };
    IrModule {
        functions: vec![main],
        entry: 0,
    }
}

/// `array-ops.js`: 500k `push(i % 251)`, suma y sort con comparador en bytecode.
/// Empaqueta `(checksum)` (además la suite de prueba verifica `a[0]==0`, `a[last]==250`, `len==500000`).
pub fn array_ops() -> IrModule {
    // func 1: cmp(x, y) { return x - y; }
    let cmp_fn = IrFunction {
        param_count: 2,
        local_count: 2,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![Stmt::Return(bin(
            BinOp::Sub,
            Expr::Local(0),
            Expr::Local(1),
        ))],
    };
    // locals: 0 = a, 1 = i, 2 = checksum
    let main = IrFunction {
        param_count: 0,
        local_count: 3,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![
            Stmt::SetLocal(0, Expr::NewArray),
            Stmt::SetLocal(1, Expr::ConstI32(0)),
            Stmt::While {
                cond: bin(BinOp::Lt, Expr::Local(1), Expr::ConstI32(500_000)),
                body: vec![
                    Stmt::ArrayPush {
                        arr: 0,
                        val: bin(BinOp::Rem, Expr::Local(1), Expr::ConstI32(251)),
                    },
                    Stmt::SetLocal(1, bin(BinOp::Add, Expr::Local(1), Expr::ConstI32(1))),
                ],
            },
            Stmt::SetLocal(2, Expr::ConstI32(0)),
            Stmt::SetLocal(1, Expr::ConstI32(0)),
            Stmt::While {
                cond: bin(
                    BinOp::Lt,
                    Expr::Local(1),
                    Expr::ArrayLen(Box::new(Expr::Local(0))),
                ),
                body: vec![
                    Stmt::SetLocal(
                        2,
                        bin(
                            BinOp::Add,
                            Expr::Local(2),
                            Expr::ArrayGet {
                                arr: Box::new(Expr::Local(0)),
                                idx: Box::new(Expr::Local(1)),
                            },
                        ),
                    ),
                    Stmt::SetLocal(1, bin(BinOp::Add, Expr::Local(1), Expr::ConstI32(1))),
                ],
            },
            Stmt::ArraySort {
                arr: 0,
                cmp_func: 1,
            },
            // Combina checksum + a[0] + a[last] + len para verificar el sort en el mismo valor.
            Stmt::Return(bin(
                BinOp::Add,
                bin(
                    BinOp::Add,
                    Expr::Local(2),
                    Expr::ArrayGet {
                        arr: Box::new(Expr::Local(0)),
                        idx: Box::new(Expr::ConstI32(0)),
                    },
                ),
                bin(
                    BinOp::Add,
                    Expr::ArrayGet {
                        arr: Box::new(Expr::Local(0)),
                        idx: Box::new(Expr::ConstI32(499_999)),
                    },
                    Expr::ArrayLen(Box::new(Expr::Local(0))),
                ),
            )),
        ],
    };
    IrModule {
        functions: vec![main, cmp_fn],
        entry: 0,
    }
}

/// `expr-bundle`: 80 funciones con expresiones compuestas, ramas y llamadas
/// cruzadas — mide densidad real de bytecode (bytes) y presión de I-cache.
pub fn expr_bundle() -> IrModule {
    let mut functions = Vec::with_capacity(81);
    let mut main_body = vec![Stmt::SetLocal(0, Expr::ConstI32(0))];
    // placeholder para main en índice 0
    functions.push(IrFunction {
        param_count: 0,
        local_count: 1,
        boxed_locals: vec![],
        upvalue_count: 0,
        body: vec![],
    });
    for i in 0..80i32 {
        let a = (i * 3 + 5) % 97 + 1;
        let b = (i * 7 + 11) % 89 + 1;
        let c = (i * 13 + 3) % 41 + 1;
        // locals: 0 = x, 1 = y, 2 = z, 3 = acc
        let body = vec![
            Stmt::SetLocal(
                1,
                bin(
                    BinOp::Rem,
                    bin(
                        BinOp::Add,
                        bin(BinOp::Mul, Expr::Local(0), Expr::ConstI32(a)),
                        Expr::ConstI32(b),
                    ),
                    Expr::ConstI32(1000),
                ),
            ),
            Stmt::SetLocal(
                2,
                bin(
                    BinOp::Mul,
                    bin(BinOp::Add, Expr::Local(0), Expr::Local(1)),
                    Expr::ConstI32(c),
                ),
            ),
            Stmt::If {
                cond: bin(BinOp::Lt, Expr::Local(1), Expr::ConstI32(500)),
                then_body: vec![Stmt::SetLocal(
                    3,
                    bin(
                        BinOp::Add,
                        bin(BinOp::Sub, Expr::Local(2), Expr::Local(1)),
                        Expr::ConstI32(i + 1),
                    ),
                )],
                else_body: vec![Stmt::SetLocal(
                    3,
                    bin(
                        BinOp::Rem,
                        bin(BinOp::Add, Expr::Local(2), Expr::Local(1)),
                        Expr::ConstI32(9973),
                    ),
                )],
            },
            Stmt::Return(bin(BinOp::Rem, Expr::Local(3), Expr::ConstI32(10_000))),
        ];
        functions.push(IrFunction {
            param_count: 1,
            local_count: 4,
            boxed_locals: vec![],
            upvalue_count: 0,
            body,
        });
        main_body.push(Stmt::SetLocal(
            0,
            bin(
                BinOp::Rem,
                bin(
                    BinOp::Add,
                    Expr::Local(0),
                    Expr::Call {
                        func: (i + 1) as u16,
                        args: vec![bin(BinOp::Add, Expr::Local(0), Expr::ConstI32(i + 10))],
                    },
                ),
                Expr::ConstI32(1_000_000),
            ),
        ));
    }
    main_body.push(Stmt::Return(Expr::Local(0)));
    functions[0].body = main_body;
    IrModule {
        functions,
        entry: 0,
    }
}

pub fn all_workloads() -> [(&'static str, IrModule); 6] {
    [
        ("arithmetic-loop", arithmetic_loop()),
        ("fibonacci", fibonacci()),
        ("closures", closures()),
        ("object-shapes", object_shapes()),
        ("array-ops", array_ops()),
        ("expr-bundle", expr_bundle()),
    ]
}
