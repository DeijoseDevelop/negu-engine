#![no_std]

pub use negu_bytecode::Program;
pub use negu_runtime::Value;

#[derive(Debug, PartialEq)]
pub enum Error {
    UnsupportedSyntax,
    BudgetExceeded,
}

pub struct Engine {
    instruction_budget: usize,
}

impl Engine {
    pub fn new(instruction_budget: usize) -> Self {
        Self { instruction_budget }
    }

    #[cfg(feature = "compiler")]
    pub fn eval(&self, source: &str) -> Result<Value, Error> {
        let program = negu_compiler::compile(source).map_err(|_| Error::UnsupportedSyntax)?;
        self.run(&program)
    }

    pub fn run(&self, program: &Program) -> Result<Value, Error> {
        negu_vm::execute(program, self.instruction_budget).map_err(|_| Error::BudgetExceeded)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use alloc::boxed::Box;
    use negu_bytecode::op;

    #[test]
    fn run_works_without_compiler_feature() {
        let program = Program {
            code: Box::new([op::LDI8, 1, op::STA, 0, op::LDI8, 2, op::ADD, 0, op::RET]),
            constants: Box::new([]),
            frame_size: 1,
        };
        assert_eq!(
            Engine::new(4).run(&program).err(),
            Some(Error::BudgetExceeded)
        );
        assert_eq!(
            Engine::new(5).run(&program).ok().and_then(Value::as_number),
            Some(3.0)
        );
    }

    #[cfg(feature = "compiler")]
    #[test]
    fn numeric_addition_uses_left_to_right_number_semantics() {
        let engine = Engine::new(16);
        assert_eq!(
            engine.eval(" 1 + 2;\n").ok().and_then(Value::as_number),
            Some(3.0)
        );
        assert_eq!(
            engine
                .eval("9007199254740992 + 1 + 1")
                .ok()
                .and_then(Value::as_number),
            Some(9_007_199_254_740_992.0)
        );
    }

    #[cfg(feature = "compiler")]
    #[test]
    fn rejects_unsupported_input_instead_of_running_a_prefix() {
        for input in ["", "1+", "01", "1;2", "1++2", "1 + x", "1.5", "2 * 3"] {
            assert_eq!(
                Engine::new(5).eval(input).err(),
                Some(Error::UnsupportedSyntax)
            );
        }
    }

    #[cfg(feature = "compiler")]
    #[test]
    fn shared_program_respects_each_instance_budget() {
        let program = negu_compiler::compile("1 + 2").unwrap();
        assert_eq!(
            Engine::new(4).run(&program).err(),
            Some(Error::BudgetExceeded)
        );
        assert_eq!(
            Engine::new(5).run(&program).ok().and_then(Value::as_number),
            Some(3.0)
        );
    }
}
