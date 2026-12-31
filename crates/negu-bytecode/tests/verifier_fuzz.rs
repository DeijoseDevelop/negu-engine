use negu_bytecode::{
    AtomEntry, CHECKSUM_END, CHECKSUM_OFFSET, Constant, ExceptionHandler, FunctionDesc,
    HandlerKind, Module, NO_ATOM, NO_PARENT_FN, SectionKind, UpvalueDesc, VerifyError, checksum,
    decode_and_verify, disassemble, encode, fn_flags, op, required_verify_scratch, verify_borrowed,
};

fn sample_valid_module() -> Module {
    // fn #0: try { acc = 1; } catch (r0) { acc = 2; } return acc;
    let code = vec![
        op::LDI8,
        1, // 0..2
        op::JMP,
        11, // 2..7 -> LDA r0 at 11
        0,
        0,
        0,
        op::LDI8,
        2, // 7..9
        op::STA,
        0, // 9..11
        op::LDA,
        0, // 11..13
        op::RET,
    ];
    let exc = vec![ExceptionHandler {
        try_start: 0,
        try_end: 7,
        handler_pc: 7,
        catch_reg: 0,
        kind: HandlerKind::Catch,
    }];
    Module {
        features: 0,
        entry_fn: 0,
        atoms: vec![AtomEntry::from_utf8("ok")],
        constants: vec![Constant::Int32(42), Constant::String(0)],
        functions: vec![FunctionDesc {
            name_atom: 0,
            arity: 0,
            frame_size: 1,
            upvalue_count: 0,
            flags: 0,
            parent_fn: NO_PARENT_FN,
            code_offset: 0,
            code_len: code.len() as u32,
            upval_offset: 0,
            exc_start: 0,
            exc_count: exc.len() as u32,
        }],
        upvalues: vec![],
        code,
        exceptions: exc,
        imports: vec![],
        exports: vec![],
        debug: vec![],
    }
}

fn resign(bytes: &mut [u8]) {
    let crc = checksum::crc64_xz_with_zero_range(bytes, CHECKSUM_OFFSET, CHECKSUM_END);
    bytes[CHECKSUM_OFFSET..CHECKSUM_END].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn round_trips_valid_nbc_and_disassembles() {
    let bytes = encode(&sample_valid_module()).unwrap();
    let verified = decode_and_verify(&bytes).unwrap();
    assert_eq!(verified.header().major, 1);
    assert_eq!(verified.header().minor, 2);
    assert_eq!(verified.functions().len(), 1);
    let text = disassemble(&verified);
    assert!(text.contains("NEGU bytecode v1.2"));
    assert!(text.contains("LDI8 1"));
    assert!(text.contains("handler Catch"));
}

#[test]
fn rejects_every_truncation_and_single_byte_corruption() {
    let valid = encode(&sample_valid_module()).unwrap();
    for len in 0..valid.len() {
        assert!(
            decode_and_verify(&valid[..len]).is_err(),
            "truncamiento len={len} debió rechazarse"
        );
    }
    for i in 0..valid.len() {
        let mut mutated = valid.clone();
        mutated[i] ^= 0xFF;
        // Cualquier mutación de un byte debe fallar (al menos por CRC-64/XZ).
        assert!(
            decode_and_verify(&mutated).is_err(),
            "bit-flip en byte {i} debió rechazarse"
        );
    }
}

#[test]
fn rejects_header_version_features_and_magic_errors() {
    let valid = encode(&sample_valid_module()).unwrap();

    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        decode_and_verify(&bad_magic).unwrap_err(),
        VerifyError::BadMagic
    );

    let mut bad_major = valid.clone();
    bad_major[4..6].copy_from_slice(&2u16.to_le_bytes());
    resign(&mut bad_major);
    assert_eq!(
        decode_and_verify(&bad_major).unwrap_err(),
        VerifyError::UnsupportedMajor(2)
    );

    let mut v10 = valid.clone();
    v10[6..8].copy_from_slice(&0u16.to_le_bytes());
    resign(&mut v10);
    assert_eq!(decode_and_verify(&v10).unwrap().header().minor, 0);

    let mut v11 = valid.clone();
    v11[6..8].copy_from_slice(&1u16.to_le_bytes());
    resign(&mut v11);
    assert_eq!(decode_and_verify(&v11).unwrap().header().minor, 1);

    let mut bad_minor = valid.clone();
    bad_minor[6..8].copy_from_slice(&3u16.to_le_bytes());
    resign(&mut bad_minor);
    assert_eq!(
        decode_and_verify(&bad_minor).unwrap_err(),
        VerifyError::UnsupportedMinor(3)
    );

    let mut bad_feat = valid.clone();
    bad_feat[8..16].copy_from_slice(&1u64.to_le_bytes());
    resign(&mut bad_feat);
    assert_eq!(
        decode_and_verify(&bad_feat).unwrap_err(),
        VerifyError::UnknownFeatures(1)
    );
}

#[test]
fn rejects_mid_instruction_jump_and_unnested_handlers() {
    // Salto a offset 1 (dentro del operando de LDI8).
    let mut bad_jump = sample_valid_module();
    bad_jump.code = vec![op::JMP, 1, 0, 0, 0, op::RET];
    bad_jump.functions[0].code_len = bad_jump.code.len() as u32;
    bad_jump.functions[0].exc_count = 0;
    bad_jump.exceptions.clear();
    let bytes = encode(&bad_jump).unwrap();
    assert_eq!(
        decode_and_verify(&bytes).unwrap_err(),
        VerifyError::InvalidJumpTarget
    );

    // Handlers cruzados: [0..4) y [2..6).
    let mut crossed = sample_valid_module();
    crossed.code = vec![op::LDI8, 1, op::LDI8, 2, op::LDI8, 3, op::RET];
    crossed.functions[0].code_len = crossed.code.len() as u32;
    crossed.exceptions = vec![
        ExceptionHandler {
            try_start: 0,
            try_end: 4,
            handler_pc: 6,
            catch_reg: 0,
            kind: HandlerKind::Catch,
        },
        ExceptionHandler {
            try_start: 2,
            try_end: 6,
            handler_pc: 6,
            catch_reg: 0,
            kind: HandlerKind::Catch,
        },
    ];
    crossed.functions[0].exc_count = 2;
    let bytes = encode(&crossed).unwrap();
    assert_eq!(
        decode_and_verify(&bytes).unwrap_err(),
        VerifyError::UnnestedExceptionHandlers
    );
}

#[test]
fn rejects_bad_upvalues_and_section_overlap() {
    let mut bad_upval = sample_valid_module();
    bad_upval.functions.push(FunctionDesc {
        name_atom: NO_ATOM,
        arity: 0,
        frame_size: 1,
        upvalue_count: 1,
        flags: 0,
        parent_fn: 0,
        code_offset: 0,
        code_len: bad_upval.code.len() as u32,
        upval_offset: 0,
        exc_start: 0,
        exc_count: 0,
    });
    bad_upval.upvalues = vec![UpvalueDesc {
        is_local: true,
        index: 5, // >= parent.frame_size (1)
    }];
    let bytes = encode(&bad_upval).unwrap();
    assert_eq!(
        decode_and_verify(&bytes).unwrap_err(),
        VerifyError::InvalidUpvalueDescriptor
    );

    // Solapamiento de sección 1 con sección 0 en el directorio.
    let mut overlapped = encode(&sample_valid_module()).unwrap();
    let sec0_offset = u64::from_le_bytes(overlapped[38..46].try_into().unwrap());
    overlapped[58..66].copy_from_slice(&sec0_offset.to_le_bytes());
    resign(&mut overlapped);
    assert_eq!(
        decode_and_verify(&overlapped).unwrap_err(),
        VerifyError::SectionOverlap
    );
}

#[test]
fn rejects_call_argument_range_past_frame_size() {
    let mut bad_call = sample_valid_module();
    bad_call.code = vec![op::CALL, 0, 5, op::RET];
    bad_call.functions[0].code_len = bad_call.code.len() as u32;
    bad_call.functions[0].frame_size = 2;
    bad_call.functions[0].exc_count = 0;
    bad_call.exceptions.clear();
    let bytes = encode(&bad_call).unwrap();
    assert_eq!(
        decode_and_verify(&bytes).unwrap_err(),
        VerifyError::InvalidRegisterIndex
    );

    let mut bad_method = sample_valid_module();
    bad_method.code = vec![op::CALL_METHOD, 1, 0, 2, op::RET];
    bad_method.functions[0].code_len = bad_method.code.len() as u32;
    bad_method.functions[0].frame_size = 3;
    bad_method.functions[0].exc_count = 0;
    bad_method.exceptions.clear();
    let bytes = encode(&bad_method).unwrap();
    assert_eq!(
        decode_and_verify(&bytes).unwrap_err(),
        VerifyError::InvalidRegisterIndex
    );
}

fn assert_borrowed_matches_owned(bytes: &[u8]) {
    let owned = decode_and_verify(bytes);
    let need = required_verify_scratch(bytes);
    let mut scratch = vec![0u8; need.unwrap_or(64).max(64)];
    let borrowed = verify_borrowed(bytes, &mut scratch);
    match (owned, borrowed) {
        (Ok(o), Ok(b)) => {
            assert_eq!(b.header(), o.header());
            assert_eq!(b.sections(), o.sections());
            assert_eq!(b.entry_fn(), o.entry_fn());
            assert_eq!(b.requires_modern_runtime(), o.requires_modern_runtime());
            assert_eq!(b.code(), o.code());
            assert_eq!(b.atom_count() as usize, o.atoms().len());
            for (i, a) in o.atoms().iter().enumerate() {
                let ba = b.atom(i as u32).unwrap();
                match a {
                    AtomEntry::Latin1(bytes) => {
                        assert!(ba.is_latin1());
                        assert_eq!(ba.as_bytes(), bytes.as_ref());
                    }
                    AtomEntry::Utf16(units) => {
                        assert!(!ba.is_latin1());
                        assert_eq!(ba.len(), units.len());
                        for (j, &u) in units.iter().enumerate() {
                            assert_eq!(ba.utf16_unit(j), Some(u));
                        }
                    }
                }
            }
            assert_eq!(b.constant_count() as usize, o.constants().len());
            for (i, c) in o.constants().iter().enumerate() {
                assert_eq!(b.constant(i as u32), Some(*c));
            }
            assert_eq!(b.function_count() as usize, o.functions().len());
            for (i, f) in o.functions().iter().enumerate() {
                assert_eq!(b.function(i as u32), Some(*f));
            }
            assert_eq!(b.upvalue_count() as usize, o.upvalues().len());
            for (i, u) in o.upvalues().iter().enumerate() {
                assert_eq!(b.upvalue(i as u32), Some(*u));
            }
            assert_eq!(b.exception_count() as usize, o.exceptions().len());
            for (i, e) in o.exceptions().iter().enumerate() {
                assert_eq!(b.exception(i as u32), Some(*e));
            }
            assert_eq!(b.import_count() as usize, o.imports().len());
            for (i, imp) in o.imports().iter().enumerate() {
                assert_eq!(b.import(i as u32), Some(*imp));
            }
            assert_eq!(b.export_count() as usize, o.exports().len());
            for (i, exp) in o.exports().iter().enumerate() {
                assert_eq!(b.export(i as u32), Some(*exp));
            }
            assert_eq!(b.debug_count() as usize, o.debug().len());
            for (i, d) in o.debug().iter().enumerate() {
                assert_eq!(b.debug_entry(i as u32), Some(*d));
                assert_eq!(
                    b.lookup_location(d.fn_idx, d.pc_offset),
                    o.lookup_location(d.fn_idx, d.pc_offset)
                );
            }
        }
        (Err(e1), Err(e2)) => assert_eq!(e1, e2, "error mismatch"),
        (o, b) => panic!(
            "resultado divergente: owned={:?}, borrowed={:?}",
            o.err(),
            b.err()
        ),
    }
}

#[test]
fn verify_borrowed_matches_owned_and_enforces_exact_scratch() {
    let valid = encode(&sample_valid_module()).unwrap();
    assert_borrowed_matches_owned(&valid);
    // Sección `Modules` omitida cuando no hay imports/exports (D6).
    let parsed = decode_and_verify(&valid).unwrap();
    assert!(
        parsed
            .sections()
            .iter()
            .all(|s| s.kind != SectionKind::Modules)
    );

    let need = required_verify_scratch(&valid).unwrap();
    assert!(need >= 1);
    let mut too_small = vec![0u8; need - 1];
    assert_eq!(
        verify_borrowed(&valid, &mut too_small).unwrap_err(),
        VerifyError::ScratchExhausted
    );
    let mut exact = vec![0u8; need];
    assert!(verify_borrowed(&valid, &mut exact).is_ok());

    for len in 0..valid.len() {
        assert_borrowed_matches_owned(&valid[..len]);
    }
    for i in 0..valid.len() {
        let mut mutated = valid.clone();
        mutated[i] ^= 0x55;
        assert_borrowed_matches_owned(&mutated);
    }

    // Ciclo `parent_fn` y `RequiresModernRuntime` por flags, BigInt y opcodes.
    let mut cycle = sample_valid_module();
    cycle.functions[0].parent_fn = 0;
    let cycle_bytes = encode(&cycle).unwrap();
    assert_borrowed_matches_owned(&cycle_bytes);
    assert_eq!(
        decode_and_verify(&cycle_bytes).unwrap_err(),
        VerifyError::FunctionCycle
    );

    let mut modern_flag = sample_valid_module();
    modern_flag.functions[0].flags = fn_flags::ASYNC;
    let mf_bytes = encode(&modern_flag).unwrap();
    assert_borrowed_matches_owned(&mf_bytes);
    assert!(
        decode_and_verify(&mf_bytes)
            .unwrap()
            .requires_modern_runtime()
    );

    let mut modern_bi = sample_valid_module();
    modern_bi.constants.push(Constant::BigInt(0));
    let mb_bytes = encode(&modern_bi).unwrap();
    assert_borrowed_matches_owned(&mb_bytes);
    assert!(
        decode_and_verify(&mb_bytes)
            .unwrap()
            .requires_modern_runtime()
    );

    // Salto inválido y handlers cruzados en `verify_borrowed`.
    let mut bad_jump = sample_valid_module();
    bad_jump.code = vec![op::JMP, 1, 0, 0, 0, op::RET];
    bad_jump.functions[0].code_len = bad_jump.code.len() as u32;
    bad_jump.functions[0].exc_count = 0;
    bad_jump.exceptions.clear();
    assert_borrowed_matches_owned(&encode(&bad_jump).unwrap());

    let mut crossed = sample_valid_module();
    crossed.code = vec![op::LDI8, 1, op::LDI8, 2, op::LDI8, 3, op::RET];
    crossed.functions[0].code_len = crossed.code.len() as u32;
    crossed.exceptions = vec![
        ExceptionHandler {
            try_start: 0,
            try_end: 4,
            handler_pc: 6,
            catch_reg: 0,
            kind: HandlerKind::Catch,
        },
        ExceptionHandler {
            try_start: 2,
            try_end: 6,
            handler_pc: 6,
            catch_reg: 0,
            kind: HandlerKind::Catch,
        },
    ];
    crossed.functions[0].exc_count = 2;
    assert_borrowed_matches_owned(&encode(&crossed).unwrap());
}

#[test]
fn frozen_nbc_v10_v11_v12_fixtures_round_trip_and_reject_future_versions() {
    // Fixture binario mínimo congelado (retorna 42), parametrizado por `minor`.
    fn build_frozen(minor: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"NEGU");
        out.extend_from_slice(&1u16.to_le_bytes()); // major
        out.extend_from_slice(&minor.to_le_bytes()); // minor
        out.extend_from_slice(&0u64.to_le_bytes()); // features
        out.extend_from_slice(&5u16.to_le_bytes()); // section_count (sin Modules ni Debug)
        out.extend_from_slice(&0u64.to_le_bytes()); // checksum placeholder
        let atoms = 0u32.to_le_bytes();
        let consts = 0u32.to_le_bytes();
        let mut funcs = Vec::new();
        funcs.extend_from_slice(&0u32.to_le_bytes()); // entry_fn
        funcs.extend_from_slice(&1u32.to_le_bytes()); // fn_count
        funcs.extend_from_slice(&0u32.to_le_bytes()); // upval_count
        funcs.extend_from_slice(&u32::MAX.to_le_bytes()); // name_atom
        funcs.extend_from_slice(&0u16.to_le_bytes()); // arity
        funcs.extend_from_slice(&1u16.to_le_bytes()); // frame_size
        funcs.extend_from_slice(&0u16.to_le_bytes()); // upvalue_count
        funcs.extend_from_slice(&0u16.to_le_bytes()); // flags
        funcs.extend_from_slice(&u32::MAX.to_le_bytes()); // parent_fn
        funcs.extend_from_slice(&0u32.to_le_bytes()); // code_offset
        funcs.extend_from_slice(&3u32.to_le_bytes()); // code_len
        funcs.extend_from_slice(&0u32.to_le_bytes()); // upval_offset
        funcs.extend_from_slice(&0u32.to_le_bytes()); // exc_start
        funcs.extend_from_slice(&0u32.to_le_bytes()); // exc_count
        let code = [op::LDI8, 42, op::RET];
        let exc = 0u32.to_le_bytes();
        let payload_start = 34 + 5 * 20;
        let total =
            payload_start + atoms.len() + consts.len() + funcs.len() + code.len() + exc.len();
        out.extend_from_slice(&(total as u64).to_le_bytes());

        let mut off = payload_start as u64;
        for (kind, len) in [
            (1u16, atoms.len()),
            (2u16, consts.len()),
            (3u16, funcs.len()),
            (4u16, code.len()),
            (5u16, exc.len()),
        ] {
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&(len as u64).to_le_bytes());
            off += len as u64;
        }
        out.extend_from_slice(&atoms);
        out.extend_from_slice(&consts);
        out.extend_from_slice(&funcs);
        out.extend_from_slice(&code);
        out.extend_from_slice(&exc);
        resign(&mut out);
        out
    }

    for minor in [0u16, 1, 2] {
        let img = build_frozen(minor);
        assert_borrowed_matches_owned(&img);
        let m = decode_and_verify(&img).unwrap();
        assert_eq!(m.header().major, 1);
        assert_eq!(m.header().minor, minor);
    }

    let v13 = build_frozen(3);
    assert_eq!(
        decode_and_verify(&v13).unwrap_err(),
        VerifyError::UnsupportedMinor(3)
    );
    let mut v20 = build_frozen(0);
    v20[4..6].copy_from_slice(&2u16.to_le_bytes());
    resign(&mut v20);
    assert_eq!(
        decode_and_verify(&v20).unwrap_err(),
        VerifyError::UnsupportedMajor(2)
    );
    let mut bad_sec = build_frozen(2);
    bad_sec[34..36].copy_from_slice(&99u16.to_le_bytes());
    resign(&mut bad_sec);
    assert_eq!(
        decode_and_verify(&bad_sec).unwrap_err(),
        VerifyError::UnknownSection(99)
    );

    if let Some(dir) = std::env::var_os("NEGU_EXPORT_FIXTURES") {
        let dir = std::path::Path::new(&dir);
        for minor in 0..=2 {
            std::fs::write(dir.join(format!("v1{minor}.nbc")), build_frozen(minor)).unwrap();
        }
        std::fs::write(dir.join("v13.nbc"), v13).unwrap();
        std::fs::write(dir.join("v20.nbc"), v20).unwrap();
        std::fs::write(dir.join("corrupt.nbc"), bad_sec).unwrap();
    }
}
