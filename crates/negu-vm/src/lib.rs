#![no_std]

pub mod proto;

use negu_bytecode::Program;
use negu_runtime::{Value, ops};

#[derive(Debug)]
pub struct BudgetExceeded;

pub fn execute(program: &Program, budget: usize) -> Result<Value, BudgetExceeded> {
    // One initial load followed by one instruction per addition.
    if program.additions.len() >= budget {
        return Err(BudgetExceeded);
    }
    let mut result = Value::from_f64(program.first);
    for operand in &program.additions {
        result = ops::add(result, Value::from_f64(*operand)).unwrap_or(Value::NAN);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use alloc::boxed::Box;

    #[test]
    fn enforces_exact_instruction_budget() {
        let single = Program {
            first: 7.0,
            additions: Box::new([]),
        };
        assert!(execute(&single, 0).is_err());
        assert_eq!(
            execute(&single, 1).ok().and_then(Value::as_number),
            Some(7.0)
        );

        let sum = Program {
            first: 1.0,
            additions: Box::new([2.0, 3.0]),
        };
        assert!(execute(&sum, 2).is_err());
        assert_eq!(execute(&sum, 3).ok().and_then(Value::as_number), Some(6.0));
    }

    #[test]
    fn preserves_left_to_right_ieee754_addition() {
        let program = Program {
            first: 9_007_199_254_740_992.0,
            additions: Box::new([1.0, 1.0]),
        };
        assert_eq!(
            execute(&program, 3).ok().and_then(Value::as_number),
            Some(9_007_199_254_740_992.0)
        );
    }

    #[test]
    fn overflows_large_sum_to_positive_infinity() {
        let program = Program {
            first: f64::MAX,
            additions: Box::new([f64::MAX]),
        };
        let n = execute(&program, 2)
            .ok()
            .and_then(Value::as_number)
            .unwrap();
        assert!(n.is_infinite() && n.is_sign_positive());
    }
}
