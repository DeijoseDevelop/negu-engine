//! Estado mutable por instancia de `negu-vm` (`VmContext`), carga compartida
//! de `Arc<VerifiedModule>` con remapeo de átomos (§19) y registro explícito de
//! capacidades del host (`register_native`, §20).

extern crate alloc;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

use negu_builtins::{Intrinsics, bootstrap};
use negu_bytecode::{AtomEntry, Constant, VerifiedModule};
use negu_gc::{FunctionTarget, GcError, Heap, HeapConfig, HeapStats, HostFnId, RootStack};
use negu_runtime::{AtomId, AtomTable, JsString, PropertyAttrs, StringHandle, Value};

/// Error de tiempo de ejecución en la VM T0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VmError {
    BudgetExceeded,
    StackOverflow,
    TypeError,
    InvalidBytecode,
    OutOfMemory,
    UncaughtException {
        name: alloc::string::String,
        message: alloc::string::String,
        stack: alloc::string::String,
    },
}

impl From<GcError> for VmError {
    fn from(err: GcError) -> Self {
        match err {
            GcError::OutOfMemory | GcError::HandleTableExhausted => Self::OutOfMemory,
            GcError::InvalidHandle => Self::TypeError,
        }
    }
}

/// Callback de host inyectado explícitamente (p. ej. `print` en `negu-cli` o
/// `$262` en `test262-runner`).
pub type HostCallback = Box<dyn FnMut(&mut VmContext, Value, &[Value]) -> Result<Value, VmError>>;

/// Módulo `.nbc` verificado enlazado a la tabla de átomos e strings de una
/// instancia concreta (el `Arc<VerifiedModule>` es inmutable y compartible).
pub struct LoadedModule {
    pub module: Arc<VerifiedModule>,
    pub atom_map: Vec<AtomId>,
    pub string_consts: Vec<Option<StringHandle>>,
}

/// Estado mutable aislado de una instancia de VM (§19).
pub struct VmContext {
    pub heap: Heap,
    pub atoms: AtomTable,
    pub intrinsics: Intrinsics,
    pub roots: RootStack,
    pub modules: Vec<LoadedModule>,
    pub host_fns: Vec<HostCallback>,
    pub max_call_depth: usize,
    pub last_budget_left: usize,
}

impl VmContext {
    pub fn new(config: HeapConfig) -> Result<Self, VmError> {
        let mut heap = Heap::new(config);
        let mut atoms = AtomTable::with_builtins();
        let intrinsics = bootstrap(&mut heap, &mut atoms)?;
        Ok(Self {
            heap,
            atoms,
            intrinsics,
            roots: RootStack::new(),
            modules: Vec::new(),
            host_fns: Vec::new(),
            max_call_depth: 1024,
            last_budget_left: 0,
        })
    }

    pub fn with_max_call_depth(mut self, depth: usize) -> Self {
        self.max_call_depth = depth;
        self
    }

    pub fn heap_stats(&self) -> HeapStats {
        self.heap.stats()
    }

    /// Registra un `Arc<VerifiedModule>` en esta instancia, remapeando sus
    /// átomos locales a los `AtomId` de esta instancia.
    pub fn load_module(&mut self, module: Arc<VerifiedModule>) -> Result<u32, VmError> {
        let mut atom_map = Vec::with_capacity(module.atoms().len());
        for entry in module.atoms() {
            let js = match entry {
                AtomEntry::Latin1(bytes) => JsString::from_latin1(bytes.to_vec()),
                AtomEntry::Utf16(units) => JsString::from_utf16(units),
            };
            atom_map.push(self.atoms.intern_js(js));
        }

        let mut string_consts = Vec::with_capacity(module.constants().len());
        for c in module.constants() {
            match *c {
                Constant::String(atom_idx) => {
                    let s = match &module.atoms()[atom_idx as usize] {
                        AtomEntry::Latin1(bytes) => JsString::from_latin1(bytes.to_vec()),
                        AtomEntry::Utf16(units) => JsString::from_utf16(units),
                    };
                    let handle = self.heap.alloc_string(s, &self.intrinsics)?;
                    // Raíz permanente para constantes string del módulo.
                    self.roots.push(Value::from_string(handle));
                    string_consts.push(Some(handle));
                }
                _ => string_consts.push(None),
            }
        }

        let id = u32::try_from(self.modules.len()).map_err(|_| VmError::OutOfMemory)?;
        self.modules.push(LoadedModule {
            module,
            atom_map,
            string_consts,
        });
        Ok(id)
    }

    /// Registra una función nativa del host en el objeto global (`global_obj`).
    pub fn register_native(
        &mut self,
        name: &str,
        arity: u8,
        callback: HostCallback,
    ) -> Result<(), VmError> {
        let id = u16::try_from(self.host_fns.len()).map_err(|_| VmError::OutOfMemory)?;
        self.host_fns.push(callback);
        let atom = self.atoms.intern_str(name);
        let func = self.heap.alloc_function(
            Some(self.intrinsics.function_proto),
            atom,
            arity,
            FunctionTarget::Host(HostFnId(id)),
            Vec::new(),
            &self.intrinsics,
        )?;
        self.heap.set_property_attrs(
            self.intrinsics.global_obj,
            atom,
            Value::from_object(func),
            PropertyAttrs::DATA_DEFAULT,
            &self.intrinsics,
        )?;
        Ok(())
    }

    /// Formatea un valor JS usando el estándar `ToString` para diagnósticos.
    pub fn format_value(&self, v: Value) -> alloc::string::String {
        crate::ops::to_string_lossy(&self.heap, v)
    }
}
