#![no_std]

use negu_bytecode::Program;
use negu_runtime::Value;

#[derive(Debug)]
pub struct BudgetExceeded;

pub fn execute(program: &Program, budget: usize) -> Result<Value, BudgetExceeded> {
    // One initial load followed by one instruction per addition.
    if program.additions.len() >= budget {
        return Err(BudgetExceeded);
    }
    let mut result = program.first;
    for operand in &program.additions {
        result += operand;
    }
    Ok(Value::Number(result))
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
        assert_eq!(execute(&single, 1).ok(), Some(Value::Number(7.0)));

        let sum = Program {
            first: 1.0,
            additions: Box::new([2.0, 3.0]),
        };
        assert!(execute(&sum, 2).is_err());
        assert_eq!(execute(&sum, 3).ok(), Some(Value::Number(6.0)));
    }

    #[test]
    fn preserves_left_to_right_ieee754_addition() {
        let program = Program {
            first: 9_007_199_254_740_992.0,
            additions: Box::new([1.0, 1.0]),
        };
        assert_eq!(
            execute(&program, 3).ok(),
            Some(Value::Number(9_007_199_254_740_992.0))
        );
    }

    #[test]
    fn overflows_large_sum_to_positive_infinity() {
        let program = Program {
            first: f64::MAX,
            additions: Box::new([f64::MAX]),
        };
        match execute(&program, 2).ok() {
            Some(Value::Number(n)) => assert!(n.is_infinite() && n.is_sign_positive()),
            None => panic!("debió caber en el presupuesto"),
        }
    }
}
