use negu_bytecode::Program;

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

pub fn compile(source: &str) -> Result<Program, SyntaxError> {
    let source = source.trim_end_matches([' ', '\t', '\r', '\n']);
    let mut terms = source.strip_suffix(';').unwrap_or(source).split('+');
    let first = integer(terms.next().ok_or(SyntaxError)?)?;
    let additions = terms.map(integer).collect::<Result<_, _>>()?;
    Ok(Program { first, additions })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unsigned_integers_and_additions() {
        let single = compile("0").unwrap();
        assert_eq!(single.first, 0.0);
        assert!(single.additions.is_empty());

        let sum = compile("  1 + 2 ; \r\n").unwrap();
        assert_eq!(sum.first, 1.0);
        assert_eq!(&*sum.additions, &[2.0]);

        let huge = compile(&"9".repeat(400)).unwrap();
        assert!(huge.first.is_infinite() && huge.first.is_sign_positive());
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
