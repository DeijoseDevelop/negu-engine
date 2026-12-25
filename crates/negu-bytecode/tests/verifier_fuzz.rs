use negu_bytecode::{
    AtomEntry, CHECKSUM_END, CHECKSUM_OFFSET, Constant, ExceptionHandler, FunctionDesc,
    HandlerKind, Module, NO_ATOM, NO_PARENT_FN, UpvalueDesc, VerifyError, checksum,
    decode_and_verify, disassemble, encode, op,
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
