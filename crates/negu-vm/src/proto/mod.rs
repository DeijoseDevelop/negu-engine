//! Prototipos temporales de Fase 1 para comparar tres ISAs virtuales
//! (pila, registros y acumulador) compartiendo `Compact64`, `handle_raw`
//! (`ADR-0006`), `negu_runtime::ops` y exactamente las mismas cargas.

extern crate alloc;

pub mod accumulator;
pub mod ir;
pub mod register;
pub mod stack;
pub mod workloads;

use alloc::boxed::Box;
use alloc::vec::Vec;
use negu_runtime::{ObjectHandle, Value};

/// Límite máximo de frames activos (protege contra recursión infinita).
pub const MAX_CALL_DEPTH: usize = 256;

/// Identificador interno de celda mutable capturada por closures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellHandle(pub u32);

/// Error unificado para los tres prototipos de VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmError {
    BudgetExceeded,
    StackOverflow,
    TypeError,
    InvalidBytecode,
    InvalidHandle,
}

/// Resultado de ejecución de un programa en cualquiera de las tres VMs.
#[derive(Clone, Copy, Debug)]
pub struct ExecResult {
    pub value: Value,
    pub dispatches: u64,
}

/// Resumen de tamaño de bytecode compilado (flujo en bytes reales,
/// independiente de `#[repr(Rust)]`).
#[derive(Clone, Copy, Debug)]
pub struct BytecodeMetrics {
    pub code_bytes: usize,
    pub const_count: usize,
    pub func_count: usize,
    pub max_frame_slots: usize,
}

#[derive(Clone, Debug)]
pub struct ClosureData {
    pub func_id: u16,
    pub upvalues: Box<[CellHandle]>,
}

/// Almacenamiento temporal de objetos, arrays y celdas usando handles
/// indexados sin generación interna (`handle_raw`, `ADR-0006`).
pub struct Store {
    obj_offsets: Vec<u32>,
    obj_heap: Vec<Value>,
    arrays: Vec<Vec<Value>>,
    cells: Vec<Value>,
    closures: Vec<ClosureData>,
}

// Espacio de etiquetas de tipo para diferenciar qué colección respalda un
// ObjectHandle en este store provisional de Fase 1 (antes de shapes/GC).
const KIND_OBJ: u32 = 0;
const KIND_ARR: u32 = 1;
const KIND_CLO: u32 = 2;
const KIND_SHIFT: u32 = 30;
const IDX_MASK: u32 = (1 << KIND_SHIFT) - 1;

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl Store {
    pub fn new() -> Self {
        Self {
            obj_offsets: Vec::new(),
            obj_heap: Vec::new(),
            arrays: Vec::new(),
            cells: Vec::new(),
            closures: Vec::new(),
        }
    }

    #[inline]
    pub fn alloc_obj3(&mut self, x: Value, y: Value, z: Value) -> Result<ObjectHandle, VmError> {
        let idx = self.obj_offsets.len() as u32;
        if idx > IDX_MASK {
            return Err(VmError::InvalidHandle);
        }
        let off = self.obj_heap.len() as u32;
        self.obj_heap.extend_from_slice(&[x, y, z]);
        self.obj_offsets.push(off);
        Ok(ObjectHandle((KIND_OBJ << KIND_SHIFT) | idx))
    }

    #[inline]
    pub fn get_field(&self, handle: ObjectHandle, slot: u8) -> Result<Value, VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_OBJ || slot >= 3 {
            return Err(VmError::InvalidHandle);
        }
        let idx = (raw & IDX_MASK) as usize;
        let off = *self.obj_offsets.get(idx).ok_or(VmError::InvalidHandle)? as usize;
        self.obj_heap
            .get(off + slot as usize)
            .copied()
            .ok_or(VmError::InvalidHandle)
    }

    #[inline]
    pub fn alloc_array(&mut self) -> Result<ObjectHandle, VmError> {
        let idx = self.arrays.len() as u32;
        if idx > IDX_MASK {
            return Err(VmError::InvalidHandle);
        }
        self.arrays.push(Vec::new());
        Ok(ObjectHandle((KIND_ARR << KIND_SHIFT) | idx))
    }

    #[inline]
    pub fn array_push(&mut self, handle: ObjectHandle, val: Value) -> Result<(), VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_ARR {
            return Err(VmError::TypeError);
        }
        let arr = self
            .arrays
            .get_mut((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)?;
        arr.push(val);
        Ok(())
    }

    #[inline]
    pub fn array_len(&self, handle: ObjectHandle) -> Result<usize, VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_ARR {
            return Err(VmError::TypeError);
        }
        Ok(self
            .arrays
            .get((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)?
            .len())
    }

    #[inline]
    pub fn array_get(&self, handle: ObjectHandle, idx: usize) -> Result<Value, VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_ARR {
            return Err(VmError::TypeError);
        }
        let arr = self
            .arrays
            .get((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)?;
        Ok(arr.get(idx).copied().unwrap_or(Value::UNDEFINED))
    }

    #[inline]
    pub fn array_set(
        &mut self,
        handle: ObjectHandle,
        idx: usize,
        val: Value,
    ) -> Result<(), VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_ARR {
            return Err(VmError::TypeError);
        }
        let arr = self
            .arrays
            .get_mut((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)?;
        if idx < arr.len() {
            arr[idx] = val;
        }
        Ok(())
    }

    pub fn array_take(&mut self, handle: ObjectHandle) -> Result<Vec<Value>, VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_ARR {
            return Err(VmError::TypeError);
        }
        let arr = self
            .arrays
            .get_mut((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)?;
        Ok(core::mem::take(arr))
    }

    pub fn array_restore(&mut self, handle: ObjectHandle, vals: Vec<Value>) -> Result<(), VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_ARR {
            return Err(VmError::TypeError);
        }
        let arr = self
            .arrays
            .get_mut((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)?;
        *arr = vals;
        Ok(())
    }

    #[inline]
    pub fn alloc_cell(&mut self, initial: Value) -> CellHandle {
        let idx = self.cells.len() as u32;
        self.cells.push(initial);
        CellHandle(idx)
    }

    #[inline]
    pub fn get_cell(&self, cell: CellHandle) -> Result<Value, VmError> {
        self.cells
            .get(cell.0 as usize)
            .copied()
            .ok_or(VmError::InvalidHandle)
    }

    #[inline]
    pub fn set_cell(&mut self, cell: CellHandle, val: Value) -> Result<(), VmError> {
        let slot = self
            .cells
            .get_mut(cell.0 as usize)
            .ok_or(VmError::InvalidHandle)?;
        *slot = val;
        Ok(())
    }

    #[inline]
    pub fn alloc_closure(
        &mut self,
        func_id: u16,
        upvalues: Box<[CellHandle]>,
    ) -> Result<ObjectHandle, VmError> {
        let idx = self.closures.len() as u32;
        if idx > IDX_MASK {
            return Err(VmError::InvalidHandle);
        }
        self.closures.push(ClosureData { func_id, upvalues });
        Ok(ObjectHandle((KIND_CLO << KIND_SHIFT) | idx))
    }

    #[inline]
    pub fn get_closure(&self, handle: ObjectHandle) -> Result<&ClosureData, VmError> {
        let raw = handle.0;
        if (raw >> KIND_SHIFT) != KIND_CLO {
            return Err(VmError::TypeError);
        }
        self.closures
            .get((raw & IDX_MASK) as usize)
            .ok_or(VmError::InvalidHandle)
    }
}

#[cold]
#[inline(never)]
pub(crate) fn cold_err(err: VmError) -> Result<ExecResult, VmError> {
    Err(err)
}

#[inline]
pub(crate) fn read_u16(code: &[u8], pc: &mut usize) -> Result<u16, VmError> {
    let bytes = code.get(*pc..*pc + 2).ok_or(VmError::InvalidBytecode)?;
    *pc += 2;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

#[inline]
pub(crate) fn read_u32(code: &[u8], pc: &mut usize) -> Result<u32, VmError> {
    let bytes = code.get(*pc..*pc + 4).ok_or(VmError::InvalidBytecode)?;
    *pc += 4;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[inline]
pub(crate) fn read_u8(code: &[u8], pc: &mut usize) -> Result<u8, VmError> {
    let b = *code.get(*pc).ok_or(VmError::InvalidBytecode)?;
    *pc += 1;
    Ok(b)
}

#[inline]
pub(crate) fn read_i8(code: &[u8], pc: &mut usize) -> Result<i8, VmError> {
    Ok(read_u8(code, pc)? as i8)
}

#[inline]
pub(crate) fn patch_u32(code: &mut [u8], pos: usize, value: u32) {
    code[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
}

#[inline]
pub(crate) fn exec_binop(op: ir::BinOp, lhs: Value, rhs: Value) -> Result<Value, VmError> {
    use ir::BinOp;
    use negu_runtime::ops;
    match op {
        BinOp::Add => ops::add(lhs, rhs).ok_or(VmError::TypeError),
        BinOp::Sub => ops::sub(lhs, rhs).ok_or(VmError::TypeError),
        BinOp::Mul => ops::mul(lhs, rhs).ok_or(VmError::TypeError),
        BinOp::Div => ops::div(lhs, rhs).ok_or(VmError::TypeError),
        BinOp::Rem => ops::rem(lhs, rhs).ok_or(VmError::TypeError),
        BinOp::Lt => ops::lt(lhs, rhs)
            .map(Value::from_bool)
            .ok_or(VmError::TypeError),
        BinOp::Le => ops::le(lhs, rhs)
            .map(Value::from_bool)
            .ok_or(VmError::TypeError),
    }
}

/// Helper común de ordenamiento con comparador ejecutado en bytecode (evita
/// que el sort sea 100% nativo en Rust y oculte el coste de llamada de VM).
pub(crate) fn sort_array_with_cmp<F>(
    store: &mut Store,
    arr_handle: ObjectHandle,
    mut cmp_fn: F,
) -> Result<(), VmError>
where
    F: FnMut(&mut Store, Value, Value) -> Result<Value, VmError>,
{
    let mut vals = store.array_take(arr_handle)?;
    let mut err: Option<VmError> = None;
    vals.sort_by(|&a, &b| {
        if err.is_some() {
            return core::cmp::Ordering::Equal;
        }
        match cmp_fn(store, a, b).and_then(|v| v.as_number().ok_or(VmError::TypeError)) {
            Ok(d) if d < 0.0 => core::cmp::Ordering::Less,
            Ok(d) if d > 0.0 => core::cmp::Ordering::Greater,
            Ok(_) => core::cmp::Ordering::Equal,
            Err(e) => {
                err = Some(e);
                core::cmp::Ordering::Equal
            }
        }
    });
    store.array_restore(arr_handle, vals)?;
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn all_three_vms_match_bit_for_bit_on_all_workloads() {
        let budget = 50_000_000;
        let expected: [(&str, Option<i32>); 6] = [
            ("arithmetic-loop", Some(20_000_000)),
            ("fibonacci", Some(317_811)),
            ("closures", Some(3_001_579)),
            ("object-shapes", Some(997_796_927)),
            ("array-ops", Some(62_999_278)),
            ("expr-bundle", None),
        ];
        for (name, module) in workloads::all_workloads() {
            let sp = stack::compile(&module);
            let rp = register::compile(&module);
            let ap = accumulator::compile(&module);
            let sr = stack::execute::<true>(&sp, budget).expect(name);
            let rr = register::execute::<true>(&rp, budget).expect(name);
            let ar = accumulator::execute::<true>(&ap, budget).expect(name);
            assert_eq!(
                sr.value.raw_bits(),
                rr.value.raw_bits(),
                "stack vs register divergió en {name}"
            );
            assert_eq!(
                sr.value.raw_bits(),
                ar.value.raw_bits(),
                "stack vs accumulator divergió en {name}"
            );
            if let Some((_, Some(oracle))) = expected.iter().find(|(w, _)| *w == name) {
                assert_eq!(
                    sr.value.as_int32(),
                    Some(*oracle),
                    "oráculo falló en {name}"
                );
            }
        }
    }

    #[test]
    fn all_three_vms_preserve_signed_zero_overflow_and_budget() {
        use ir::{BinOp, Expr, IrFunction, IrModule, Stmt, bin};
        let cases = [
            // (-1) * 0 -> -0.0
            bin(BinOp::Mul, Expr::ConstI32(-1), Expr::ConstI32(0)),
            // i32::MAX + 1 -> f64(2147483648.0)
            bin(BinOp::Add, Expr::ConstI32(i32::MAX), Expr::ConstI32(1)),
            // 0 / 0 -> NaN canónico
            bin(BinOp::Div, Expr::ConstI32(0), Expr::ConstI32(0)),
        ];
        for expr in cases {
            let module = IrModule {
                functions: vec![IrFunction {
                    param_count: 0,
                    local_count: 0,
                    boxed_locals: vec![],
                    upvalue_count: 0,
                    body: vec![Stmt::Return(expr)],
                }],
                entry: 0,
            };
            let s = stack::execute::<false>(&stack::compile(&module), 10)
                .unwrap()
                .value;
            let r = register::execute::<false>(&register::compile(&module), 10)
                .unwrap()
                .value;
            let a = accumulator::execute::<false>(&accumulator::compile(&module), 10)
                .unwrap()
                .value;
            assert_eq!(s.raw_bits(), r.raw_bits());
            assert_eq!(s.raw_bits(), a.raw_bits());
        }

        // Presupuesto agotado en bucle
        let loop_mod = workloads::arithmetic_loop();
        assert_eq!(
            stack::execute::<false>(&stack::compile(&loop_mod), 5).unwrap_err(),
            VmError::BudgetExceeded
        );
        assert_eq!(
            register::execute::<false>(&register::compile(&loop_mod), 5).unwrap_err(),
            VmError::BudgetExceeded
        );
        assert_eq!(
            accumulator::execute::<false>(&accumulator::compile(&loop_mod), 5).unwrap_err(),
            VmError::BudgetExceeded
        );
    }
}
