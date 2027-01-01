//! Registro de operaciones y finalizadores de objetos/funciones del host (`ADR-0127`).
//!
//! Las operaciones viven en `VmContext` y se invocan en el hilo propietario en
//! puntos seguros de propiedad, llamada o GC. El GC solo devuelve el `token`
//! liberado; nunca ejecuta finalizadores durante el barrido.

extern crate alloc;

use alloc::boxed::Box;
use alloc::rc::Rc;

use negu_runtime::Value;

use crate::context::{VmContext, VmError};

pub type HostGetFn = dyn Fn(&mut VmContext, Value, Value) -> Result<Option<Value>, VmError>;
pub type HostSetFn = dyn Fn(&mut VmContext, Value, Value, Value) -> Result<Option<bool>, VmError>;
pub type HostHasFn = dyn Fn(&mut VmContext, Value, Value, bool) -> Result<Option<bool>, VmError>;
pub type HostDeleteFn = dyn Fn(&mut VmContext, Value, Value) -> Result<Option<bool>, VmError>;
pub type HostKeysFn = dyn Fn(&mut VmContext, Value, u32) -> Result<Option<Value>, VmError>;
pub type HostCallFn =
    dyn Fn(&mut VmContext, Value, &[Value], bool, Value) -> Result<Value, VmError>;

#[derive(Default)]
pub struct HostObjectOps {
    pub get: Option<Box<HostGetFn>>,
    pub set: Option<Box<HostSetFn>>,
    pub has: Option<Box<HostHasFn>>,
    pub delete: Option<Box<HostDeleteFn>>,
    pub keys: Option<Box<HostKeysFn>>,
    pub call: Option<Box<HostCallFn>>,
}

pub struct HostObjectEntry {
    pub ops: Rc<HostObjectOps>,
    pub finalizer: Option<Box<dyn FnOnce()>>,
}
