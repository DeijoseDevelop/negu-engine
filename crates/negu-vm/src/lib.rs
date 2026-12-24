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
