use negu_bytecode::{Program, op};

#[derive(Debug)]
pub struct SyntaxError;

fn integer(token: &str) -> Result<f64, SyntaxError> {
    let digits = token.trim_matches([' ', '\t', '\r', '\n']);
    if digits.is_empty()
        || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(SyntaxError);
    }
    digits.parse().map_err(|_| SyntaxError)
}

fn intern_constant(constants: &mut Vec<u64>, value: f64) -> Result<u16, SyntaxError> {
    let bits = value.to_bits();
    if let Some(pos) = constants.iter().position(|&k| k == bits) {
        return Ok(pos as u16);
    }
    let idx = u16::try_from(constants.len()).map_err(|_| SyntaxError)?;
    constants.push(bits);
    Ok(idx)
}

fn emit_number(
    code: &mut Vec<u8>,
    constants: &mut Vec<u64>,
    value: f64,
) -> Result<(), SyntaxError> {
    if value.is_finite() && value.fract() == 0.0 && (0.0..=127.0).contains(&value) {
        code.push(op::LDI8);
        code.push(value as i8 as u8);
    } else {
        let k = intern_constant(constants, value)?;
        code.push(op::LDK);
        code.extend_from_slice(&k.to_le_bytes());
    }
    Ok(())
}

pub fn compile(source: &str) -> Result<Program, SyntaxError> {
    let source = source.trim_end_matches([' ', '\t', '\r', '\n']);
    let mut terms = source.strip_suffix(';').unwrap_or(source).split('+');
    let first = integer(terms.next().ok_or(SyntaxError)?)?;

    let mut code = Vec::new();
    let mut constants = Vec::new();
    emit_number(&mut code, &mut constants, first)?;

    let mut has_additions = false;
    for term in terms {
        let operand = integer(term)?;
        has_additions = true;
        code.push(op::STA);
        code.push(0);
        emit_number(&mut code, &mut constants, operand)?;
        code.push(op::ADD);
        code.push(0);
    }
    code.push(op::RET);

    Ok(Program {
        code: code.into_boxed_slice(),
        constants: constants.into_boxed_slice(),
        frame_size: u8::from(has_additions),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_compact_accumulator_bytecode_for_integers_and_sums() {
        let single = compile("0").unwrap();
        assert_eq!(&*single.code, &[op::LDI8, 0, op::RET]);
        assert!(single.constants.is_empty());
        assert_eq!(single.frame_size, 0);

        let sum = compile("  1 + 2 ; \r\n").unwrap();
        assert_eq!(
            &*sum.code,
            &[op::LDI8, 1, op::STA, 0, op::LDI8, 2, op::ADD, 0, op::RET]
        );
        assert!(sum.constants.is_empty());
        assert_eq!(sum.frame_size, 1);

        let huge = compile(&"9".repeat(400)).unwrap();
        assert_eq!(huge.constants.len(), 1);
        let decoded = f64::from_bits(huge.constants[0]);
        assert!(decoded.is_infinite() && decoded.is_sign_positive());
    }

    #[test]
    fn rejects_invalid_tokens_and_trailing_operators() {
        for input in [
            "", " ", ";", "01", "1+", "+1", "1++2", "1;;", "-1", "1.5", "1+a",
        ] {
            assert!(compile(input).is_err(), "debió rechazarse: {input:?}");
        }
    }
}
