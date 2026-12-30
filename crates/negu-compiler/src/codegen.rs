//! Emisor de bytecode de acumulador y serializador `.nbc` v1.0 (`ADR-0012`).
//!
//! Convención de registros:
//! - Los parámetros `0..arity` llegan en los registros `0..arity`.
//! - En el script raíz (`fn #0`), `var` y `function` se alojan en el objeto
//!   global (`DECL_GLOBAL` / `LOAD_GLOBAL` / `STORE_GLOBAL`); `let`/`const`
//!   en registros (o `Cell` si son capturados).
//! - En funciones anidadas, toda variable local no capturada vive en un
//!   registro puro; las capturadas se promueven a `UpvalueCell` (`MAKE_CELL`).
//! - Cualquier operando de registro/constante/átomo/función/upvalue que supere
//!   el ancho compacto emite automáticamente el prefijo `op::WIDE`.

use std::collections::{BTreeMap, BTreeSet};

use negu_bytecode::{
    AtomEntry, Constant, DebugEntry, ExceptionHandler, FunctionDesc, HandlerKind, Module,
    ModuleExport, ModuleImport, NO_ATOM, NO_PARENT_FN, UpvalueDesc, encode, fn_flags, op,
};

use crate::ast::*;
use crate::error::CompileError;
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::hir::{self, FnAnalysis, ScopeAnalysis};
use crate::span::{LineIndex, Span};

#[derive(Clone, Copy, Debug, Default)]
pub struct CompileOptions {
    pub emit_debug: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    Local(u16),
    Cell(u16),
    Upvalue(u16),
    Global(u32),
}

struct Scope {
    start_pc: u32,
    bindings: BTreeMap<String, Binding>,
    tdz: FxHashSet<String>,
    consts: FxHashSet<String>,
}

struct LoopCtx {
    labels: Vec<String>,
    breaks: Vec<usize>,
    continues: Vec<usize>,
    is_switch: bool,
    is_block: bool,
}

fn is_loop_or_switch(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::While { .. }
        | StmtKind::DoWhile { .. }
        | StmtKind::For { .. }
        | StmtKind::ForIn { .. }
        | StmtKind::ForOf { .. }
        | StmtKind::Switch { .. } => true,
        StmtKind::Labeled { body, .. } => is_loop_or_switch(body),
        _ => false,
    }
}

struct FinallyEntry {
    body: Vec<Stmt>,
    loop_depth: usize,
    close_iter_reg: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LastStore {
    Reg(u16),
    Upval(u16),
    Cell(u16),
}

struct FnBuilder {
    name_atom: u32,
    arity: u16,
    expected_len: u16,
    flags: u16,
    parent_idx: Option<usize>,
    is_script: bool,
    is_strict: bool,
    is_arrow: bool,
    var_scope_base: usize,
    captured: FxHashSet<String>,
    captured_by_value: FxHashSet<String>,
    local_debug_names: Option<Vec<negu_bytecode::LocalVarSpan>>,
    scopes: Vec<Scope>,
    upvalues: Vec<UpvalueDesc>,
    upvalue_map: FxHashMap<String, (u16, bool)>,
    code: Vec<u8>,
    exceptions: Vec<ExceptionHandler>,
    debug: Vec<(u32, u32, u32)>,
    next_reg: u16,
    max_reg: u16,
    loops: Vec<LoopCtx>,
    pending_labels: Vec<String>,
    active_finally: Vec<FinallyEntry>,
    /// Si estamos en el script raíz y se evalúa una sentencia de expresión,
    /// guardamos el último valor para que `negu run` / `eval` lo retorne.
    script_result_reg: Option<u16>,
    last_store: Option<LastStore>,
    last_was_ret: bool,
}

impl FnBuilder {
    fn new(
        name_atom: u32,
        arity: u16,
        flags: u16,
        parent_idx: Option<usize>,
        is_script: bool,
        is_strict: bool,
        captured: FxHashSet<String>,
    ) -> Self {
        Self {
            name_atom,
            arity,
            expected_len: arity,
            flags,
            parent_idx,
            is_script,
            is_strict,
            is_arrow: (flags & fn_flags::ARROW) != 0,
            var_scope_base: 0,
            captured,
            captured_by_value: FxHashSet::default(),
            local_debug_names: None,
            scopes: vec![Scope {
                start_pc: 0,
                bindings: BTreeMap::new(),
                tdz: FxHashSet::default(),
                consts: FxHashSet::default(),
            }],
            upvalues: Vec::new(),
            upvalue_map: FxHashMap::default(),
            code: Vec::new(),
            exceptions: Vec::new(),
            debug: Vec::new(),
            next_reg: arity,
            max_reg: arity,
            loops: Vec::new(),
            pending_labels: Vec::new(),
            active_finally: Vec::new(),
            script_result_reg: None,
            last_store: None,
            last_was_ret: false,
        }
    }

    fn alloc_reg(&mut self) -> Result<u16, CompileError> {
        let r = self.next_reg;
        self.next_reg = self
            .next_reg
            .checked_add(1)
            .ok_or_else(|| CompileError::resource(Span::default(), "demasiados registros"))?;
        if self.next_reg > self.max_reg {
            self.max_reg = self.next_reg;
        }
        Ok(r)
    }

    fn alloc_contiguous(&mut self, count: u16) -> Result<u16, CompileError> {
        let base = self.next_reg;
        self.next_reg = self
            .next_reg
            .checked_add(count)
            .ok_or_else(|| CompileError::resource(Span::default(), "demasiados registros"))?;
        if self.next_reg > self.max_reg {
            self.max_reg = self.next_reg;
        }
        Ok(base)
    }

    fn free_to(&mut self, mark: u16) {
        if mark < self.next_reg {
            self.next_reg = mark;
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(Scope {
            start_pc: self.debug_pc(),
            bindings: BTreeMap::new(),
            tdz: FxHashSet::default(),
            consts: FxHashSet::default(),
        });
    }

    fn record_names(names: &mut Vec<negu_bytecode::LocalVarSpan>, scope: Scope, end_pc: u32) {
        for (name, binding) in scope.bindings {
            if !name.starts_with('\0')
                && let Binding::Local(r) | Binding::Cell(r) = binding
            {
                names.push(negu_bytecode::LocalVarSpan {
                    name,
                    reg: r,
                    start_pc: scope.start_pc,
                    end_pc,
                })
            }
        }
    }
    fn pop_scope(&mut self) {
        if self.scopes.len() > 1
            && let Some(scope) = self.scopes.pop()
            && let Some(names) = self.local_debug_names.as_mut()
        {
            Self::record_names(names, scope, self.code.len() as u32)
        }
    }

    fn lookup_local(&self, name: &str) -> Option<(Binding, bool, bool)> {
        for s in self.scopes.iter().rev() {
            if let Some(&b) = s.bindings.get(name) {
                return Some((b, s.tdz.contains(name), s.consts.contains(name)));
            }
        }
        None
    }

    fn clear_peephole(&mut self) {
        self.last_store = None;
        self.last_was_ret = false;
    }

    fn debug_pc(&self) -> u32 {
        self.code.len() as u32
    }

    fn pc(&mut self) -> u32 {
        self.clear_peephole();
        self.code.len() as u32
    }

    fn push_exception(&mut self, h: ExceptionHandler) {
        self.clear_peephole();
        self.exceptions.push(h);
    }

    fn emit_u8(&mut self, b: u8) {
        self.clear_peephole();
        self.code.push(b);
    }

    fn emit_op(&mut self, opcode: u8) {
        self.code.push(opcode);
        self.last_store = None;
        self.last_was_ret = opcode == op::RET;
    }

    fn emit_reg_op(&mut self, opcode: u8, reg: u16) {
        match opcode {
            op::LDA if self.last_store == Some(LastStore::Reg(reg)) => return,
            op::LOAD_UPVAL if self.last_store == Some(LastStore::Upval(reg)) => return,
            op::LOAD_CELL if self.last_store == Some(LastStore::Cell(reg)) => return,
            _ => {}
        }
        if reg <= u8::MAX as u16 {
            self.code.push(opcode);
            self.code.push(reg as u8);
        } else {
            self.code.push(op::WIDE);
            self.code.push(opcode);
            self.code.extend_from_slice(&reg.to_le_bytes());
        }
        self.last_was_ret = false;
        self.last_store = match opcode {
            op::STA => Some(LastStore::Reg(reg)),
            op::STORE_UPVAL => Some(LastStore::Upval(reg)),
            op::STORE_CELL => Some(LastStore::Cell(reg)),
            _ => None,
        };
    }

    fn emit_reg_reg(&mut self, opcode: u8, r1: u16, r2: u16) {
        self.clear_peephole();
        if r1 <= u8::MAX as u16 && r2 <= u8::MAX as u16 {
            self.code.push(opcode);
            self.code.push(r1 as u8);
            self.code.push(r2 as u8);
        } else {
            self.code.push(op::WIDE);
            self.code.push(opcode);
            self.code.extend_from_slice(&r1.to_le_bytes());
            self.code.extend_from_slice(&r2.to_le_bytes());
        }
    }

    fn emit_reg_cnt(&mut self, opcode: u8, r: u16, cnt: u16) {
        self.emit_reg_reg(opcode, r, cnt);
    }

    fn emit_reg_reg_cnt(&mut self, opcode: u8, r1: u16, r2: u16, cnt: u16) {
        self.clear_peephole();
        if r1 <= u8::MAX as u16 && r2 <= u8::MAX as u16 && cnt <= u8::MAX as u16 {
            self.code.push(opcode);
            self.code.push(r1 as u8);
            self.code.push(r2 as u8);
            self.code.push(cnt as u8);
        } else {
            self.code.push(op::WIDE);
            self.code.push(opcode);
            self.code.extend_from_slice(&r1.to_le_bytes());
            self.code.extend_from_slice(&r2.to_le_bytes());
            self.code.extend_from_slice(&cnt.to_le_bytes());
        }
    }

    fn emit_u16_idx_op(&mut self, opcode: u8, idx: u32) {
        self.clear_peephole();
        if idx <= u16::MAX as u32 {
            self.code.push(opcode);
            self.code.extend_from_slice(&(idx as u16).to_le_bytes());
        } else {
            self.code.push(op::WIDE);
            self.code.push(opcode);
            self.code.extend_from_slice(&idx.to_le_bytes());
        }
    }

    fn emit_reg_atom(&mut self, opcode: u8, reg: u16, atom: u32) {
        self.clear_peephole();
        if reg <= u8::MAX as u16 && atom <= u16::MAX as u32 {
            self.code.push(opcode);
            self.code.push(reg as u8);
            self.code.extend_from_slice(&(atom as u16).to_le_bytes());
        } else {
            self.code.push(op::WIDE);
            self.code.push(opcode);
            self.code.extend_from_slice(&reg.to_le_bytes());
            self.code.extend_from_slice(&atom.to_le_bytes());
        }
    }

    fn emit_atom_atom(&mut self, opcode: u8, a1: u32, a2: u32) {
        self.clear_peephole();
        if a1 <= u16::MAX as u32 && a2 <= u16::MAX as u32 {
            self.code.push(opcode);
            self.code.extend_from_slice(&(a1 as u16).to_le_bytes());
            self.code.extend_from_slice(&(a2 as u16).to_le_bytes());
        } else {
            self.code.push(op::WIDE);
            self.code.push(opcode);
            self.code.extend_from_slice(&a1.to_le_bytes());
            self.code.extend_from_slice(&a2.to_le_bytes());
        }
    }

    fn emit_def_method(&mut self, reg: u16, atom: u32, flags: u8) {
        self.clear_peephole();
        if reg <= u8::MAX as u16 && atom <= u16::MAX as u32 {
            self.code.push(op::DEF_METHOD);
            self.code.push(reg as u8);
            self.code.extend_from_slice(&(atom as u16).to_le_bytes());
            self.code.push(flags);
        } else {
            self.code.push(op::WIDE);
            self.code.push(op::DEF_METHOD);
            self.code.extend_from_slice(&reg.to_le_bytes());
            self.code.extend_from_slice(&atom.to_le_bytes());
            self.code.push(flags);
        }
    }

    fn emit_jump(&mut self, opcode: u8) -> usize {
        self.clear_peephole();
        self.code.push(opcode);
        let patch = self.code.len();
        self.code.extend_from_slice(&0u32.to_le_bytes());
        patch
    }

    fn emit_jump_to(&mut self, opcode: u8, target: u32) {
        self.clear_peephole();
        self.code.push(opcode);
        self.code.extend_from_slice(&target.to_le_bytes());
    }

    fn patch_jump(&mut self, patch: usize, target: u32) {
        self.clear_peephole();
        self.code[patch..patch + 4].copy_from_slice(&target.to_le_bytes());
    }

    fn emit_number(&mut self, n: f64, consts: &mut ConstPool) -> Result<(), CompileError> {
        let is_neg_zero = n == 0.0 && n.is_sign_negative();
        if !is_neg_zero && n.is_finite() && n.fract() == 0.0 {
            if (-128.0..=127.0).contains(&n) {
                self.emit_op(op::LDI8);
                self.emit_u8(n as i8 as u8);
                return Ok(());
            }
            if (i32::MIN as f64..=i32::MAX as f64).contains(&n) {
                let k = consts.intern(Constant::Int32(n as i32))?;
                self.emit_u16_idx_op(op::LDK, k);
                return Ok(());
            }
        }
        let k = consts.intern(Constant::Float64(n.to_bits()))?;
        self.emit_u16_idx_op(op::LDK, k);
        Ok(())
    }
}

struct AtomPool {
    latin1_map: FxHashMap<Box<[u8]>, u32>,
    utf16_map: FxHashMap<Box<[u16]>, u32>,
}

impl AtomPool {
    fn new() -> Self {
        Self {
            latin1_map: FxHashMap::default(),
            utf16_map: FxHashMap::default(),
        }
    }

    fn intern_latin1_bytes(&mut self, bytes: &[u8]) -> Result<u32, CompileError> {
        if let Some(&id) = self.latin1_map.get(bytes) {
            return Ok(id);
        }
        let id = u32::try_from(self.latin1_map.len() + self.utf16_map.len())
            .map_err(|_| CompileError::resource(Span::default(), "tabla de átomos llena"))?;
        let owned: Box<[u8]> = Box::from(bytes);
        self.latin1_map.insert(owned, id);
        Ok(id)
    }

    fn intern_utf16(&mut self, units: &[u16]) -> Result<u32, CompileError> {
        if units.iter().all(|&u| u <= 0xFF) {
            let bytes: Vec<u8> = units.iter().map(|&u| u as u8).collect();
            return self.intern_latin1_bytes(&bytes);
        }
        if let Some(&id) = self.utf16_map.get(units) {
            return Ok(id);
        }
        let id = u32::try_from(self.latin1_map.len() + self.utf16_map.len())
            .map_err(|_| CompileError::resource(Span::default(), "tabla de átomos llena"))?;
        let owned: Box<[u16]> = Box::from(units);
        self.utf16_map.insert(owned, id);
        Ok(id)
    }

    fn into_entries(self) -> Vec<AtomEntry> {
        let mut entries =
            vec![AtomEntry::Latin1(Box::default()); self.latin1_map.len() + self.utf16_map.len()];
        for (bytes, id) in self.latin1_map {
            entries[id as usize] = AtomEntry::Latin1(bytes);
        }
        for (units, id) in self.utf16_map {
            entries[id as usize] = AtomEntry::Utf16(units);
        }
        entries
    }

    fn intern_str(&mut self, s: &str) -> Result<u32, CompileError> {
        if s.is_ascii() {
            return self.intern_latin1_bytes(s.as_bytes());
        }
        if s.chars().all(|c| (c as u32) <= 0xFF) {
            let bytes: Vec<u8> = s.chars().map(|c| c as u8).collect();
            return self.intern_latin1_bytes(&bytes);
        }
        let units: Vec<u16> = s.encode_utf16().collect();
        self.intern_utf16(&units)
    }
}

struct ConstPool {
    entries: Vec<Constant>,
    map: FxHashMap<ConstKey, u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum ConstKey {
    Float64(u64),
    Int32(i32),
    String(u32),
    BigInt(u32),
    Function(u32),
    Null,
    Undefined,
    Bool(bool),
}

impl ConstPool {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            map: FxHashMap::default(),
        }
    }

    fn intern(&mut self, c: Constant) -> Result<u32, CompileError> {
        // Canonicalizar NaN (`negu_runtime::CANONICAL_NAN_BITS`) sin fusionar -0.0 y +0.0.
        const CANONICAL_NAN_BITS: u64 = 0x7ff8_0000_0000_0000;
        let c = match c {
            Constant::Float64(b) if f64::from_bits(b).is_nan() => {
                Constant::Float64(CANONICAL_NAN_BITS)
            }
            other => other,
        };
        let key = match c {
            Constant::Float64(b) => ConstKey::Float64(b),
            Constant::Int32(n) => ConstKey::Int32(n),
            Constant::String(a) => ConstKey::String(a),
            Constant::BigInt(a) => ConstKey::BigInt(a),
            Constant::Function(f) => ConstKey::Function(f),
            Constant::Null => ConstKey::Null,
            Constant::Undefined => ConstKey::Undefined,
            Constant::Bool(b) => ConstKey::Bool(b),
        };
        if let Some(&id) = self.map.get(&key) {
            return Ok(id);
        }
        let id = u32::try_from(self.entries.len())
            .map_err(|_| CompileError::resource(Span::default(), "pool de constantes lleno"))?;
        self.entries.push(c);
        self.map.insert(key, id);
        Ok(id)
    }
}

pub fn compile_script_to_nbc(
    source: &str,
    script: &Script,
    analysis: ScopeAnalysis,
    opts: CompileOptions,
) -> Result<Vec<u8>, CompileError> {
    compile_inner(source, script, analysis, opts, false, None)
}

pub fn compile_module_to_nbc(
    source: &str,
    script: &Script,
    analysis: ScopeAnalysis,
    opts: CompileOptions,
) -> Result<Vec<u8>, CompileError> {
    compile_inner(source, script, analysis, opts, true, None)
}

fn collect_module_meta(
    stmts: &[Stmt],
    exported_locals: &mut BTreeMap<String, Vec<String>>,
    extra_captured: &mut FxHashSet<String>,
) {
    for s in stmts {
        match &s.kind {
            StmtKind::Import { specifiers, .. } => {
                for sp in specifiers {
                    match sp {
                        ImportSpec::Default(n)
                        | ImportSpec::Named { local: n, .. }
                        | ImportSpec::Namespace(n) => {
                            extra_captured.insert(n.clone());
                        }
                    }
                }
            }
            StmtKind::Export(exp) => match exp {
                ExportKind::Named {
                    decl: Some(d),
                    source: None,
                    ..
                } => match &d.kind {
                    StmtKind::VarDecl { decls, .. } => {
                        for decl in decls {
                            let mut names = BTreeSet::new();
                            hir::collect_pattern_names(&decl.pattern, &mut names);
                            for n in names {
                                extra_captured.insert(n.clone());
                                exported_locals.entry(n.clone()).or_default().push(n);
                            }
                        }
                    }
                    StmtKind::FunctionDecl(f) => {
                        if let Some(n) = &f.name {
                            extra_captured.insert(n.clone());
                            exported_locals
                                .entry(n.clone())
                                .or_default()
                                .push(n.clone());
                        }
                    }
                    StmtKind::ClassDecl(c) => {
                        if let Some(n) = &c.name {
                            extra_captured.insert(n.clone());
                            exported_locals
                                .entry(n.clone())
                                .or_default()
                                .push(n.clone());
                        }
                    }
                    _ => {}
                },
                ExportKind::Named {
                    decl: None,
                    specifiers,
                    source: None,
                } => {
                    for (local, exported) in specifiers {
                        extra_captured.insert(local.clone());
                        exported_locals
                            .entry(local.clone())
                            .or_default()
                            .push(exported.clone());
                    }
                }
                ExportKind::DefaultFn(f) => {
                    if let Some(n) = &f.name {
                        extra_captured.insert(n.clone());
                        exported_locals
                            .entry(n.clone())
                            .or_default()
                            .push(String::from("default"));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

pub(crate) fn compile_inner(
    source: &str,
    script: &Script,
    analysis: ScopeAnalysis,
    opts: CompileOptions,
    is_module: bool,
    locals: Option<&mut crate::LocalNames>,
) -> Result<Vec<u8>, CompileError> {
    compile_inner_opt(source, script, analysis, opts, is_module, locals, true)
}

pub(crate) fn compile_inner_opt(
    source: &str,
    script: &Script,
    analysis: ScopeAnalysis,
    opts: CompileOptions,
    is_module: bool,
    mut locals: Option<&mut crate::LocalNames>,
    optimize: bool,
) -> Result<Vec<u8>, CompileError> {
    let lines = opts.emit_debug.then(|| LineIndex::new(source));
    let mut exported_locals: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut root_cap = analysis.root.captured;
    let root_captures_this = analysis.root.captures_this;
    if is_module {
        collect_module_meta(&script.body, &mut exported_locals, &mut root_cap);
    }
    let mut compiler = Compiler {
        atoms: AtomPool::new(),
        consts: ConstPool::new(),
        fns: Vec::new(),
        fn_analyses: analysis.by_span,
        lines,
        imports: Vec::new(),
        exports: Vec::new(),
        exported_locals,
        next_class_id: 1,
        private_scopes: Vec::new(),
        static_this_reg: None,
        pending_ctor_fields: None,
        super_binding: "\0super_proto",
        expr_depth: 0,
        fn_depth: 0,
        pattern_depth: 0,
        optimize,
    };

    compiler.fns.push(FnBuilder::new(
        NO_ATOM,
        0,
        if script.strict || is_module {
            fn_flags::STRICT
        } else {
            0
        },
        None,
        !is_module,
        script.strict || is_module,
        root_cap,
    ));

    compiler.fns[0].local_debug_names = locals.is_some().then(Vec::new);
    let res_reg = compiler.fns[0].alloc_reg()?;
    compiler.fns[0].script_result_reg = Some(res_reg);
    compiler.fns[0].emit_op(op::LD_UNDEF);
    compiler.fns[0].emit_reg_op(op::STA, res_reg);
    if root_captures_this {
        let this_cell = compiler.fns[0].alloc_reg()?;
        compiler.fns[0].emit_op(op::LD_THIS);
        compiler.fns[0].emit_reg_op(op::MAKE_CELL, this_cell);
        compiler.fns[0].scopes[0]
            .bindings
            .insert(String::from("\0this"), Binding::Cell(this_cell));
    }

    if is_module {
        // Primero resolvemos y enlazamos todas las importaciones (hoisting ESM).
        for s in &script.body {
            if let StmtKind::Import { specifiers, source } = &s.kind {
                compiler.emit_import_stmt(0, specifiers, source)?;
            }
        }
    }

    compiler.emit_script_or_fn_body(0, &script.body, true)?;
    let r = compiler.fns[0].script_result_reg.unwrap_or(0);
    compiler.fns[0].emit_reg_op(op::LDA, r);
    compiler.fns[0].emit_op(op::RET);

    // Ensamblar módulo `.nbc` plano.
    let mut code = Vec::new();
    let mut upvalues = Vec::new();
    let mut exceptions = Vec::new();
    let mut debug = Vec::new();
    let mut functions = Vec::with_capacity(compiler.fns.len());

    for (fn_idx, fb) in compiler.fns.into_iter().enumerate() {
        if let Some(out) = locals.as_mut()
            && let Some(mut names) = fb.local_debug_names
        {
            for scope in fb.scopes.into_iter().rev() {
                FnBuilder::record_names(&mut names, scope, fb.code.len() as u32)
            }
            out.push(names);
        }
        let code_offset = code.len() as u32;
        let code_len = fb.code.len() as u32;
        code.extend_from_slice(&fb.code);

        let upval_offset = upvalues.len() as u32;
        let upvalue_count = fb.upvalues.len() as u16;
        upvalues.extend(fb.upvalues);

        let exc_start = exceptions.len() as u32;
        let exc_count = fb.exceptions.len() as u32;
        exceptions.extend(fb.exceptions);

        for (pc_offset, line, col) in fb.debug {
            debug.push(DebugEntry {
                fn_idx: fn_idx as u32,
                pc_offset,
                line,
                col,
            });
        }

        functions.push(FunctionDesc {
            name_atom: fb.name_atom,
            arity: fb.arity,
            frame_size: fb.max_reg,
            upvalue_count,
            flags: fb.flags,
            parent_fn: fb.parent_idx.map(|p| p as u32).unwrap_or(NO_PARENT_FN),
            code_offset,
            code_len,
            upval_offset,
            exc_start,
            exc_count,
        });
    }

    let module = Module {
        features: 0,
        entry_fn: 0,
        atoms: compiler.atoms.into_entries(),
        constants: compiler.consts.entries,
        functions,
        upvalues,
        code,
        exceptions,
        imports: compiler.imports,
        exports: compiler.exports,
        debug,
    };

    encode(&module)
        .map_err(|_| CompileError::resource(Span::default(), "módulo .nbc demasiado grande"))
}

struct Compiler {
    atoms: AtomPool,
    consts: ConstPool,
    fns: Vec<FnBuilder>,
    fn_analyses: FxHashMap<(u32, u32), FnAnalysis>,
    lines: Option<LineIndex>,
    imports: Vec<ModuleImport>,
    exports: Vec<ModuleExport>,
    exported_locals: BTreeMap<String, Vec<String>>,
    next_class_id: u32,
    private_scopes: Vec<(u32, FxHashMap<String, String>)>,
    static_this_reg: Option<u16>,
    pending_ctor_fields: Option<(u32, Vec<ClassField>)>,
    super_binding: &'static str,
    expr_depth: usize,
    fn_depth: usize,
    pattern_depth: usize,
    optimize: bool,
}

#[derive(Clone, Debug)]
enum ConstVal {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(Vec<u16>),
}

impl ConstVal {
    fn to_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Number(n) => *n,
            Self::String(_) => f64::NAN,
        }
    }

    fn to_bool(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(u) => !u.is_empty(),
        }
    }
}

fn js_to_uint32(n: f64) -> u32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let t = n.trunc().rem_euclid(4_294_967_296.0);
    t as u32
}

fn js_to_int32(n: f64) -> i32 {
    js_to_uint32(n) as i32
}

fn stmt_has_hoisted(stmt: &Stmt) -> bool {
    let (v, f) = hir::collect_hoisted_vars(core::slice::from_ref(stmt));
    !v.is_empty() || !f.is_empty()
}

fn try_eval_const_expr(expr: &Expr, depth: usize) -> Option<ConstVal> {
    if depth > 64 {
        return None;
    }
    match &expr.kind {
        ExprKind::Undefined => Some(ConstVal::Undefined),
        ExprKind::Null => Some(ConstVal::Null),
        ExprKind::Bool(b) => Some(ConstVal::Bool(*b)),
        ExprKind::Number(n) => Some(ConstVal::Number(*n)),
        ExprKind::String(s) => Some(ConstVal::String(s.0.clone())),
        ExprKind::Unary { op, arg } => {
            let v = try_eval_const_expr(arg, depth + 1)?;
            match op {
                UnaryOp::Not => Some(ConstVal::Bool(!v.to_bool())),
                UnaryOp::Void => Some(ConstVal::Undefined),
                UnaryOp::Typeof => {
                    let tag = match v {
                        ConstVal::Undefined => "undefined",
                        ConstVal::Null => "object",
                        ConstVal::Bool(_) => "boolean",
                        ConstVal::Number(_) => "number",
                        ConstVal::String(_) => "string",
                    };
                    Some(ConstVal::String(tag.encode_utf16().collect()))
                }
                UnaryOp::Pos if !matches!(v, ConstVal::String(_)) => {
                    Some(ConstVal::Number(v.to_number()))
                }
                UnaryOp::Neg if !matches!(v, ConstVal::String(_)) => {
                    Some(ConstVal::Number(-v.to_number()))
                }
                UnaryOp::BitNot if !matches!(v, ConstVal::String(_)) => {
                    Some(ConstVal::Number((!js_to_int32(v.to_number())) as f64))
                }
                _ => None,
            }
        }
        ExprKind::Binary { op, left, right } => {
            let l = try_eval_const_expr(left, depth + 1)?;
            let r = try_eval_const_expr(right, depth + 1)?;
            match op {
                BinaryOp::Add => match (l, r) {
                    (ConstVal::String(mut a), ConstVal::String(b))
                        if a.len().saturating_add(b.len()) <= 256 =>
                    {
                        a.extend_from_slice(&b);
                        Some(ConstVal::String(a))
                    }
                    (ConstVal::String(_), _) | (_, ConstVal::String(_)) => None,
                    (lv, rv) => Some(ConstVal::Number(lv.to_number() + rv.to_number())),
                },
                BinaryOp::Sub
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(l.to_number() - r.to_number()))
                }
                BinaryOp::Mul
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(l.to_number() * r.to_number()))
                }
                BinaryOp::Div
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(l.to_number() / r.to_number()))
                }
                BinaryOp::Rem
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(l.to_number() % r.to_number()))
                }
                BinaryOp::Pow
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    let a = l.to_number();
                    let b = r.to_number();
                    let out = if b == 0.0 {
                        1.0
                    } else if b.is_nan() || (b.is_infinite() && a.abs() == 1.0) {
                        f64::NAN
                    } else {
                        a.powf(b)
                    };
                    Some(ConstVal::Number(out))
                }
                BinaryOp::BitAnd
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(
                        (js_to_int32(l.to_number()) & js_to_int32(r.to_number())) as f64,
                    ))
                }
                BinaryOp::BitOr
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(
                        (js_to_int32(l.to_number()) | js_to_int32(r.to_number())) as f64,
                    ))
                }
                BinaryOp::BitXor
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    Some(ConstVal::Number(
                        (js_to_int32(l.to_number()) ^ js_to_int32(r.to_number())) as f64,
                    ))
                }
                BinaryOp::Shl
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    let sh = js_to_uint32(r.to_number()) & 31;
                    Some(ConstVal::Number(
                        js_to_int32(l.to_number()).wrapping_shl(sh) as f64,
                    ))
                }
                BinaryOp::Shr
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    let sh = js_to_uint32(r.to_number()) & 31;
                    Some(ConstVal::Number(
                        js_to_int32(l.to_number()).wrapping_shr(sh) as f64,
                    ))
                }
                BinaryOp::Ushr
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    let sh = js_to_uint32(r.to_number()) & 31;
                    Some(ConstVal::Number(
                        js_to_uint32(l.to_number()).wrapping_shr(sh) as f64,
                    ))
                }
                BinaryOp::StrictEq | BinaryOp::StrictNe => {
                    let eq = match (&l, &r) {
                        (ConstVal::Undefined, ConstVal::Undefined)
                        | (ConstVal::Null, ConstVal::Null) => true,
                        (ConstVal::Bool(a), ConstVal::Bool(b)) => a == b,
                        (ConstVal::Number(a), ConstVal::Number(b)) => a == b,
                        (ConstVal::String(a), ConstVal::String(b)) => a == b,
                        _ => false,
                    };
                    Some(ConstVal::Bool(if matches!(op, BinaryOp::StrictEq) {
                        eq
                    } else {
                        !eq
                    }))
                }
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
                    if !matches!(l, ConstVal::String(_)) && !matches!(r, ConstVal::String(_)) =>
                {
                    let a = l.to_number();
                    let b = r.to_number();
                    let res = match op {
                        BinaryOp::Lt => a < b,
                        BinaryOp::Le => a <= b,
                        BinaryOp::Gt => a > b,
                        _ => a >= b,
                    };
                    Some(ConstVal::Bool(res))
                }
                _ => None,
            }
        }
        ExprKind::Logical { op, left, right } => {
            let l = try_eval_const_expr(left, depth + 1)?;
            match op {
                LogicalOp::And => {
                    if !l.to_bool() {
                        Some(l)
                    } else {
                        try_eval_const_expr(right, depth + 1)
                    }
                }
                LogicalOp::Or => {
                    if l.to_bool() {
                        Some(l)
                    } else {
                        try_eval_const_expr(right, depth + 1)
                    }
                }
                LogicalOp::Nullish => {
                    if !matches!(l, ConstVal::Undefined | ConstVal::Null) {
                        Some(l)
                    } else {
                        try_eval_const_expr(right, depth + 1)
                    }
                }
            }
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            let c = try_eval_const_expr(cond, depth + 1)?;
            if c.to_bool() {
                try_eval_const_expr(then_expr, depth + 1)
            } else {
                try_eval_const_expr(else_expr, depth + 1)
            }
        }
        _ => None,
    }
}

impl Compiler {
    fn check_strict_ident(
        &self,
        fn_idx: usize,
        span: Span,
        name: &str,
        msg: &str,
    ) -> Result<(), CompileError> {
        if self.fns[fn_idx].is_strict && matches!(name, "eval" | "arguments") {
            return Err(CompileError::syntax(span, msg));
        }
        Ok(())
    }

    fn emit_make_closure(&mut self, fn_idx: usize, child: usize) -> Result<(), CompileError> {
        self.fns[fn_idx].emit_u16_idx_op(op::MAKE_CLOSURE, child as u32);
        let expected_len = self.fns[child].expected_len;
        if expected_len != self.fns[child].arity {
            let len_atom = self.atoms.intern_str("length")?;
            let fn_reg = self.fns[fn_idx].alloc_reg()?;
            self.fns[fn_idx].emit_reg_op(op::STA, fn_reg);
            self.fns[fn_idx].emit_number(expected_len as f64, &mut self.consts)?;
            self.fns[fn_idx].emit_def_method(fn_reg, len_atom, 7);
            self.fns[fn_idx].emit_reg_op(op::LDA, fn_reg);
            self.fns[fn_idx].free_to(fn_reg);
        }
        Ok(())
    }

    fn resolve_private_atom(&mut self, span: Span, name: &str) -> Result<u32, CompileError> {
        let mut found = None;
        for (_, map) in self.private_scopes.iter().rev() {
            if let Some(mangled) = map.get(name) {
                found = Some(mangled.clone());
                break;
            }
        }
        let Some(mangled) = found else {
            return Err(CompileError::syntax(
                span,
                "identificador privado no declarado en esta clase",
            ));
        };
        self.atoms.intern_str(&mangled)
    }
    fn record_debug(&mut self, fn_idx: usize, span: Span) {
        if let Some(lines) = &self.lines {
            let (line, col) = lines.line_col(span.start);
            let pc = self.fns[fn_idx].debug_pc();
            self.fns[fn_idx].debug.push((pc, line, col));
        }
    }

    fn resolve_binding(
        &mut self,
        fn_idx: usize,
        name: &str,
    ) -> Result<(Binding, bool, bool), CompileError> {
        if let Some(found) = self.fns[fn_idx].lookup_local(name) {
            return Ok(found);
        }
        if let Some(&(u, is_const)) = self.fns[fn_idx].upvalue_map.get(name) {
            return Ok((Binding::Upvalue(u), false, is_const));
        }
        let parent = self.fns[fn_idx].parent_idx;
        if let Some(parent_idx) = parent
            && (self.fns[parent_idx].lookup_local(name).is_some()
                || self.has_ancestor_local(parent_idx, name))
        {
            let (parent_binding, _, is_const) = self.resolve_binding(parent_idx, name)?;
            let desc = match parent_binding {
                Binding::Cell(r) => UpvalueDesc {
                    is_local: true,
                    index: r,
                },
                Binding::Local(r) => UpvalueDesc {
                    is_local: true,
                    index: r,
                },
                Binding::Upvalue(u) => UpvalueDesc {
                    is_local: false,
                    index: u,
                },
                Binding::Global(a) => return Ok((Binding::Global(a), false, is_const)),
            };
            let idx = u16::try_from(self.fns[fn_idx].upvalues.len())
                .map_err(|_| CompileError::resource(Span::default(), "demasiados upvalues"))?;
            self.fns[fn_idx].upvalues.push(desc);
            self.fns[fn_idx]
                .upvalue_map
                .insert(name.to_string(), (idx, is_const));
            return Ok((Binding::Upvalue(idx), false, is_const));
        }
        let atom = self.atoms.intern_str(name)?;
        Ok((Binding::Global(atom), false, false))
    }

    fn has_ancestor_local(&self, fn_idx: usize, name: &str) -> bool {
        if self.fns[fn_idx].lookup_local(name).is_some() {
            return true;
        }
        if let Some(p) = self.fns[fn_idx].parent_idx {
            self.has_ancestor_local(p, name)
        } else {
            false
        }
    }

    fn emit_load_super_target(&mut self, fn_idx: usize) -> Result<(), CompileError> {
        let target_name = self.super_binding;
        let (b, _, _) = self.resolve_binding(fn_idx, target_name)?;
        if matches!(b, Binding::Global(_)) {
            self.fns[fn_idx].emit_op(op::LD_UNDEF);
            Ok(())
        } else {
            self.emit_load_binding(fn_idx, target_name)
        }
    }

    fn emit_load_binding(&mut self, fn_idx: usize, name: &str) -> Result<(), CompileError> {
        let (b, is_tdz, _) = self.resolve_binding(fn_idx, name)?;
        match b {
            Binding::Local(r) => {
                if is_tdz {
                    self.fns[fn_idx].emit_reg_op(op::CHECK_TDZ, r);
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, r);
            }
            Binding::Cell(r) => {
                self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, r);
                if is_tdz {
                    let tmp = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, tmp);
                    self.fns[fn_idx].emit_reg_op(op::CHECK_TDZ, tmp);
                    self.fns[fn_idx].free_to(tmp);
                }
            }
            Binding::Upvalue(u) => {
                self.fns[fn_idx].emit_reg_op(op::LOAD_UPVAL, u);
            }
            Binding::Global(a) => {
                self.fns[fn_idx].emit_u16_idx_op(op::LOAD_GLOBAL, a);
            }
        }
        Ok(())
    }

    fn emit_store_binding(&mut self, fn_idx: usize, name: &str) -> Result<(), CompileError> {
        let (b, is_tdz, is_const) = self.resolve_binding(fn_idx, name)?;
        if is_const {
            let te_atom = self.atoms.intern_str("TypeError")?;
            let msg_atom = self.atoms.intern_str("Assignment to constant variable.")?;
            let msg_k = self.consts.intern(Constant::String(msg_atom))?;
            let ctor_reg = self.fns[fn_idx].alloc_reg()?;
            let arg_reg = self.fns[fn_idx].alloc_reg()?;
            self.fns[fn_idx].emit_u16_idx_op(op::LOAD_GLOBAL, te_atom);
            self.fns[fn_idx].emit_reg_op(op::STA, ctor_reg);
            self.fns[fn_idx].emit_u16_idx_op(op::LDK, msg_k);
            self.fns[fn_idx].emit_reg_op(op::STA, arg_reg);
            self.fns[fn_idx].emit_reg_op(op::LDA, ctor_reg);
            self.fns[fn_idx].emit_reg_cnt(op::CONSTRUCT, arg_reg, 1);
            self.fns[fn_idx].emit_op(op::THROW);
            self.fns[fn_idx].free_to(ctor_reg);
            return Ok(());
        }
        match b {
            Binding::Local(r) => {
                if is_tdz {
                    self.fns[fn_idx].emit_reg_op(op::CHECK_TDZ, r);
                }
                self.fns[fn_idx].emit_reg_op(op::STA, r);
            }
            Binding::Cell(r) => {
                if is_tdz {
                    let val_tmp = self.fns[fn_idx].alloc_reg()?;
                    let cell_tmp = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, val_tmp);
                    self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, r);
                    self.fns[fn_idx].emit_reg_op(op::STA, cell_tmp);
                    self.fns[fn_idx].emit_reg_op(op::CHECK_TDZ, cell_tmp);
                    self.fns[fn_idx].emit_reg_op(op::LDA, val_tmp);
                    self.fns[fn_idx].free_to(val_tmp);
                }
                self.fns[fn_idx].emit_reg_op(op::STORE_CELL, r);
            }
            Binding::Upvalue(u) => {
                self.fns[fn_idx].emit_reg_op(op::STORE_UPVAL, u);
            }
            Binding::Global(a) => {
                self.fns[fn_idx].emit_u16_idx_op(op::STORE_GLOBAL, a);
            }
        }
        Ok(())
    }

    fn declare_var(
        &mut self,
        fn_idx: usize,
        name: &str,
        kind: VarKind,
    ) -> Result<Binding, CompileError> {
        if kind == VarKind::Var {
            if self.fns[fn_idx].is_script {
                // ECMA-262 Annex B.3.5: dentro de `catch (e)`, `var e` reutiliza
                // el binding del parámetro `catch` en lugar de escribir al global.
                if let Some(&existing) = self.fns[fn_idx]
                    .scopes
                    .get(1..)
                    .and_then(|rest| rest.iter().rev().find_map(|s| s.bindings.get(name)))
                {
                    return Ok(existing);
                }
                let atom = self.atoms.intern_str(name)?;
                self.fns[fn_idx].emit_u16_idx_op(op::DECL_GLOBAL, atom);
                return Ok(Binding::Global(atom));
            }
            let base = self.fns[fn_idx].var_scope_base;
            // `var` tiene alcance de función (o bloque `static {}`): dentro de
            // bloques reutiliza el binding existente en `scopes[base..]` (incl.
            // parámetros `catch (e)` por Annex B.3.5) sin ocultarlo.
            if let Some(&existing) = self.fns[fn_idx]
                .scopes
                .get(base..)
                .and_then(|rest| rest.iter().rev().find_map(|s| s.bindings.get(name)))
            {
                return Ok(existing);
            }
        } else if let Some(&existing) = self.fns[fn_idx]
            .scopes
            .last()
            .and_then(|s| s.bindings.get(name))
        {
            return Ok(existing);
        }
        let r = self.fns[fn_idx].alloc_reg()?;
        let captured = self.fns[fn_idx].captured.contains(name);
        let by_value = fn_idx > 0 && self.fns[fn_idx].captured_by_value.contains(name);
        let binding = if captured && !by_value {
            if matches!(kind, VarKind::Let | VarKind::Const) {
                self.fns[fn_idx].emit_op(op::LD_UNINIT);
            } else {
                self.fns[fn_idx].emit_op(op::LD_UNDEF);
            }
            self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, r);
            Binding::Cell(r)
        } else {
            if matches!(kind, VarKind::Let | VarKind::Const) {
                self.fns[fn_idx].emit_op(op::LD_UNINIT);
            } else {
                self.fns[fn_idx].emit_op(op::LD_UNDEF);
            }
            self.fns[fn_idx].emit_reg_op(op::STA, r);
            Binding::Local(r)
        };
        let target_scope = if kind == VarKind::Var {
            let base = self.fns[fn_idx].var_scope_base;
            self.fns[fn_idx].scopes.get_mut(base)
        } else {
            self.fns[fn_idx].scopes.last_mut()
        };
        if let Some(scope) = target_scope {
            scope.bindings.insert(name.to_string(), binding);
            if matches!(kind, VarKind::Let | VarKind::Const) {
                scope.tdz.insert(name.to_string());
            }
            if kind == VarKind::Const {
                scope.consts.insert(name.to_string());
            }
        }
        if fn_idx == 0
            && let Binding::Cell(cell_r) = binding
            && let Some(export_names) = self.exported_locals.get(name).cloned()
        {
            for ename in export_names {
                let ea = self.atoms.intern_str(&ename)?;
                let la = self.atoms.intern_str(name)?;
                self.exports.push(ModuleExport {
                    export_atom: ea,
                    local_atom: la,
                });
                self.fns[0].emit_reg_op(op::LDA, cell_r);
                self.fns[0].emit_u16_idx_op(op::EXPORT_BINDING, ea);
            }
        }
        Ok(binding)
    }

    fn emit_import_stmt(
        &mut self,
        fn_idx: usize,
        specifiers: &[ImportSpec],
        source: &str,
    ) -> Result<(), CompileError> {
        let mod_atom = self.atoms.intern_str(source)?;
        if specifiers.is_empty() {
            let star_atom = self.atoms.intern_str("")?;
            self.imports.push(ModuleImport {
                module_atom: mod_atom,
                export_atom: NO_ATOM,
                local_atom: NO_ATOM,
            });
            self.fns[fn_idx].emit_atom_atom(op::IMPORT_BINDING, mod_atom, star_atom);
            return Ok(());
        }
        for sp in specifiers {
            match sp {
                ImportSpec::Default(local) => {
                    let exp_atom = self.atoms.intern_str("default")?;
                    let loc_atom = self.atoms.intern_str(local)?;
                    self.imports.push(ModuleImport {
                        module_atom: mod_atom,
                        export_atom: exp_atom,
                        local_atom: loc_atom,
                    });
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_atom_atom(op::IMPORT_BINDING, mod_atom, exp_atom);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                        scope.bindings.insert(local.clone(), Binding::Cell(r));
                    }
                }
                ImportSpec::Named { imported, local } => {
                    let exp_atom = self.atoms.intern_str(imported)?;
                    let loc_atom = self.atoms.intern_str(local)?;
                    self.imports.push(ModuleImport {
                        module_atom: mod_atom,
                        export_atom: exp_atom,
                        local_atom: loc_atom,
                    });
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_atom_atom(op::IMPORT_BINDING, mod_atom, exp_atom);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                        scope.bindings.insert(local.clone(), Binding::Cell(r));
                    }
                }
                ImportSpec::Namespace(local) => {
                    let exp_atom = self.atoms.intern_str("*")?;
                    let loc_atom = self.atoms.intern_str(local)?;
                    self.imports.push(ModuleImport {
                        module_atom: mod_atom,
                        export_atom: exp_atom,
                        local_atom: loc_atom,
                    });
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_atom_atom(op::IMPORT_BINDING, mod_atom, exp_atom);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                        scope.bindings.insert(local.clone(), Binding::Local(r));
                    }
                }
            }
        }
        Ok(())
    }

    fn init_binding(&mut self, fn_idx: usize, name: &str, binding: Binding) {
        match binding {
            Binding::Local(r) => self.fns[fn_idx].emit_reg_op(op::STA, r),
            Binding::Cell(r) => self.fns[fn_idx].emit_reg_op(op::STORE_CELL, r),
            Binding::Upvalue(u) => self.fns[fn_idx].emit_reg_op(op::STORE_UPVAL, u),
            Binding::Global(a) => self.fns[fn_idx].emit_u16_idx_op(op::STORE_GLOBAL, a),
        }
        for s in self.fns[fn_idx].scopes.iter_mut().rev() {
            if s.bindings.contains_key(name) {
                s.tdz.remove(name);
                break;
            }
        }
    }

    fn predeclare_block_lexicals(
        &mut self,
        fn_idx: usize,
        stmts: &[Stmt],
    ) -> Result<(), CompileError> {
        for (name, kind) in hir::collect_block_lexicals(stmts) {
            let _ = self.declare_var(fn_idx, &name, kind)?;
        }
        Ok(())
    }

    fn emit_script_or_fn_body(
        &mut self,
        fn_idx: usize,
        stmts: &[Stmt],
        is_script: bool,
    ) -> Result<(), CompileError> {
        let (vars, _) = hir::collect_hoisted_vars(stmts);
        for v in vars {
            let _ = self.declare_var(fn_idx, &v, VarKind::Var)?;
        }
        self.predeclare_block_lexicals(fn_idx, stmts)?;
        // Hoisting de declaraciones `function`.
        for s in stmts {
            if let StmtKind::FunctionDecl(f) = &s.kind
                && let Some(name) = &f.name
            {
                let child = self.compile_function(fn_idx, f, 0)?;
                self.emit_make_closure(fn_idx, child)?;
                self.emit_store_binding(fn_idx, name)?;
            }
        }
        for s in stmts {
            if matches!(s.kind, StmtKind::FunctionDecl(_)) {
                continue;
            }
            self.emit_stmt(fn_idx, s, is_script)?;
        }
        Ok(())
    }

    fn compile_function(
        &mut self,
        parent_idx: usize,
        func: &Function,
        extra_flags: u16,
    ) -> Result<usize, CompileError> {
        self.compile_function_with_fields(parent_idx, func, extra_flags, None, false)
    }

    fn compile_function_with_fields(
        &mut self,
        parent_idx: usize,
        func: &Function,
        extra_flags: u16,
        ctor_inits: Option<(u32, &[ClassField])>,
        defer_fields: bool,
    ) -> Result<usize, CompileError> {
        const MAX_FN_DEPTH: usize = 256;
        if self.fn_depth >= MAX_FN_DEPTH {
            return Err(CompileError::recursion(func.span));
        }
        let saved_expr_depth = self.expr_depth;
        self.expr_depth = 0;
        self.fn_depth += 1;
        let child_idx = self.fns.len();
        let name_atom = match &func.name {
            Some(n) => self.atoms.intern_str(n)?,
            None => NO_ATOM,
        };
        let mut flags = extra_flags;
        if func.strict || self.fns[parent_idx].is_strict {
            flags |= fn_flags::STRICT;
        }
        if func.is_arrow {
            flags |= fn_flags::ARROW;
        }
        if func.is_generator {
            flags |= fn_flags::GENERATOR;
        }
        if func.is_async {
            flags |= fn_flags::ASYNC;
        }
        let fn_analysis = self
            .fn_analyses
            .get(&(func.span.start, func.span.end))
            .cloned()
            .unwrap_or_default();
        let has_rest = func.params.iter().any(|p| p.is_rest);
        if has_rest {
            flags |= fn_flags::HAS_REST;
        }
        if has_rest || (!func.is_arrow && fn_analysis.uses_args) {
            flags |= fn_flags::USES_ARGS;
        }
        let arity = u16::try_from(func.params.iter().filter(|p| !p.is_rest).count())
            .map_err(|_| CompileError::resource(func.span, "demasiados parámetros"))?;
        let saved_static_this = self.static_this_reg.take();
        let saved_pending_fields = if !func.is_arrow {
            self.pending_ctor_fields.take()
        } else {
            None
        };
        if defer_fields && let Some((cid, fields)) = ctor_inits {
            self.pending_ctor_fields = Some((cid, fields.to_vec()));
        }

        self.fns.push(FnBuilder::new(
            name_atom,
            arity,
            flags,
            Some(parent_idx),
            false,
            flags & fn_flags::STRICT != 0,
            fn_analysis.captured,
        ));
        let child_idx_pre = self.fns.len() - 1;
        self.fns[child_idx_pre].captured_by_value = fn_analysis.captured_by_value;
        let mut expected_len = 0u16;
        for p in &func.params {
            if p.is_rest || p.default.is_some() {
                break;
            }
            expected_len += 1;
        }
        self.fns[child_idx].expected_len = expected_len;
        self.fns[child_idx].local_debug_names =
            self.fns[0].local_debug_names.is_some().then(Vec::new);

        let build_res = (|| -> Result<(), CompileError> {
            if !func.is_arrow && fn_analysis.captures_this {
                let this_cell = self.fns[child_idx].alloc_reg()?;
                if flags & fn_flags::DERIVED_CTOR != 0 {
                    self.fns[child_idx].emit_op(op::LD_HOLE);
                } else {
                    self.fns[child_idx].emit_op(op::LD_THIS);
                }
                self.fns[child_idx].emit_reg_op(op::MAKE_CELL, this_cell);
                if let Some(scope) = self.fns[child_idx].scopes.last_mut() {
                    scope
                        .bindings
                        .insert(String::from("\0this"), Binding::Cell(this_cell));
                }
            }
            if !func.is_arrow && fn_analysis.captures_new_target {
                let nt_cell = self.fns[child_idx].alloc_reg()?;
                self.fns[child_idx].emit_op(op::LD_NEW_TARGET);
                self.fns[child_idx].emit_reg_op(op::MAKE_CELL, nt_cell);
                if let Some(scope) = self.fns[child_idx].scopes.last_mut() {
                    scope
                        .bindings
                        .insert(String::from("\0new_target"), Binding::Cell(nt_cell));
                }
            }

            // Enlazar parámetros (promoviendo a Cell si fueron capturados).
            let mut seen_params = FxHashSet::default();
            for param in &func.params {
                if let PatternKind::Ident(ref name) = param.pattern.kind {
                    if (self.fns[child_idx].is_strict || func.is_arrow)
                        && !seen_params.insert(name.as_str())
                    {
                        return Err(CompileError::syntax(
                            param.span,
                            "parámetro duplicado no permitido",
                        ));
                    }
                    self.check_strict_ident(
                        child_idx,
                        param.span,
                        name,
                        "nombre de parámetro reservado en modo estricto",
                    )?;
                }
            }
            if let Some(fname) = &func.name {
                self.check_strict_ident(
                    child_idx,
                    func.span,
                    fname,
                    "nombre de función reservado en modo estricto",
                )?;
            }
            for (i, param) in func.params.iter().enumerate() {
                let param_reg = i as u16;
                if param_reg >= self.fns[child_idx].next_reg {
                    self.fns[child_idx].next_reg = param_reg + 1;
                    if self.fns[child_idx].next_reg > self.fns[child_idx].max_reg {
                        self.fns[child_idx].max_reg = self.fns[child_idx].next_reg;
                    }
                }
                if let PatternKind::Ident(ref name) = param.pattern.kind
                    && !param.is_rest
                {
                    if let Some(default_expr) = &param.default {
                        self.fns[child_idx].emit_reg_op(op::LDA, param_reg);
                        let tmp_undef = self.fns[child_idx].alloc_reg()?;
                        self.fns[child_idx].emit_op(op::LD_UNDEF);
                        self.fns[child_idx].emit_reg_op(op::STA, tmp_undef);
                        self.fns[child_idx].emit_reg_op(op::LDA, param_reg);
                        self.fns[child_idx].emit_reg_op(op::STRICT_EQ, tmp_undef);
                        let skip = self.fns[child_idx].emit_jump(op::JMP_FALSE);
                        self.emit_expr(child_idx, default_expr)?;
                        self.fns[child_idx].emit_reg_op(op::STA, param_reg);
                        let end = self.fns[child_idx].pc();
                        self.fns[child_idx].patch_jump(skip, end);
                        self.fns[child_idx].free_to(tmp_undef);
                    }
                    let is_cap = self.fns[child_idx].captured.contains(name);
                    let by_val = self.fns[child_idx].captured_by_value.contains(name);
                    if is_cap && !by_val {
                        let cell_reg = self.fns[child_idx].alloc_reg()?;
                        self.fns[child_idx].emit_reg_op(op::LDA, param_reg);
                        self.fns[child_idx].emit_reg_op(op::MAKE_CELL, cell_reg);
                        if let Some(scope) = self.fns[child_idx].scopes.last_mut() {
                            scope.bindings.insert(name.clone(), Binding::Cell(cell_reg));
                        }
                    } else if let Some(scope) = self.fns[child_idx].scopes.last_mut() {
                        scope
                            .bindings
                            .insert(name.clone(), Binding::Local(param_reg));
                    }
                } else if param.is_rest {
                    self.predeclare_pattern(child_idx, &param.pattern, VarKind::Var)?;
                    let rest_arr = self.fns[child_idx].alloc_reg()?;
                    let args_reg = self.fns[child_idx].alloc_reg()?;
                    let len_reg = self.fns[child_idx].alloc_reg()?;
                    let idx_reg = self.fns[child_idx].alloc_reg()?;
                    let one_reg = self.fns[child_idx].alloc_reg()?;
                    self.fns[child_idx].emit_op(op::NEW_ARRAY);
                    self.fns[child_idx].emit_reg_op(op::STA, rest_arr);
                    self.fns[child_idx].emit_op(op::LD_ARGS);
                    self.fns[child_idx].emit_reg_op(op::STA, args_reg);
                    let len_atom = self.atoms.intern_str("length")?;
                    self.fns[child_idx].emit_u16_idx_op(op::GET_PROP, len_atom);
                    self.fns[child_idx].emit_reg_op(op::STA, len_reg);
                    self.fns[child_idx].emit_number(i as f64, &mut self.consts)?;
                    self.fns[child_idx].emit_reg_op(op::STA, idx_reg);
                    self.fns[child_idx].emit_op(op::LDI8);
                    self.fns[child_idx].emit_u8(1);
                    self.fns[child_idx].emit_reg_op(op::STA, one_reg);
                    let head = self.fns[child_idx].pc();
                    self.fns[child_idx].emit_reg_op(op::LDA, len_reg);
                    self.fns[child_idx].emit_reg_op(op::LT, idx_reg);
                    let done = self.fns[child_idx].emit_jump(op::JMP_FALSE);
                    self.fns[child_idx].emit_reg_op(op::LDA, idx_reg);
                    self.fns[child_idx].emit_reg_op(op::GET_ELEM, args_reg);
                    self.fns[child_idx].emit_reg_op(op::ARRAY_PUSH, rest_arr);
                    self.fns[child_idx].emit_reg_op(op::LDA, idx_reg);
                    self.fns[child_idx].emit_reg_op(op::ADD, one_reg);
                    self.fns[child_idx].emit_reg_op(op::STA, idx_reg);
                    self.fns[child_idx].emit_jump_to(op::JMP, head);
                    let end = self.fns[child_idx].pc();
                    self.fns[child_idx].patch_jump(done, end);
                    self.emit_pattern_bind(child_idx, &param.pattern, rest_arr, VarKind::Var)?;
                    self.fns[child_idx].free_to(rest_arr);
                } else {
                    self.predeclare_pattern(child_idx, &param.pattern, VarKind::Var)?;
                    if let Some(default_expr) = &param.default {
                        let tmp_undef = self.fns[child_idx].alloc_reg()?;
                        self.fns[child_idx].emit_op(op::LD_UNDEF);
                        self.fns[child_idx].emit_reg_op(op::STA, tmp_undef);
                        self.fns[child_idx].emit_reg_op(op::LDA, param_reg);
                        self.fns[child_idx].emit_reg_op(op::STRICT_EQ, tmp_undef);
                        let skip = self.fns[child_idx].emit_jump(op::JMP_FALSE);
                        self.emit_expr(child_idx, default_expr)?;
                        self.fns[child_idx].emit_reg_op(op::STA, param_reg);
                        let end = self.fns[child_idx].pc();
                        self.fns[child_idx].patch_jump(skip, end);
                        self.fns[child_idx].free_to(tmp_undef);
                    }
                    self.emit_pattern_bind(child_idx, &param.pattern, param_reg, VarKind::Var)?;
                }
            }

            if !func.is_arrow
                && fn_analysis.uses_args
                && !self.fns[child_idx].scopes[0]
                    .bindings
                    .contains_key("arguments")
            {
                let args_reg = self.fns[child_idx].alloc_reg()?;
                self.fns[child_idx].emit_op(op::LD_ARGS);
                let binding = if self.fns[child_idx].captured.contains("arguments") {
                    self.fns[child_idx].emit_reg_op(op::MAKE_CELL, args_reg);
                    Binding::Cell(args_reg)
                } else {
                    self.fns[child_idx].emit_reg_op(op::STA, args_reg);
                    Binding::Local(args_reg)
                };
                self.fns[child_idx].scopes[0]
                    .bindings
                    .insert(String::from("arguments"), binding);
            }

            if !defer_fields && let Some((class_id, fields)) = ctor_inits {
                self.emit_instance_fields(child_idx, class_id, fields)?;
            }

            self.emit_script_or_fn_body(child_idx, &func.body, false)?;
            if !self.fns[child_idx].last_was_ret {
                self.fns[child_idx].emit_op(op::LD_UNDEF);
                self.emit_derived_ret_load(child_idx)?;
                self.fns[child_idx].emit_op(op::RET);
            }
            Ok(())
        })();
        self.static_this_reg = saved_static_this;
        if !func.is_arrow {
            self.pending_ctor_fields = saved_pending_fields;
        }
        self.fn_depth = self.fn_depth.saturating_sub(1);
        self.expr_depth = saved_expr_depth;
        build_res?;
        Ok(child_idx)
    }

    fn emit_instance_fields(
        &mut self,
        fn_idx: usize,
        class_id: u32,
        fields: &[ClassField],
    ) -> Result<(), CompileError> {
        let this_reg = self.fns[fn_idx].alloc_reg()?;
        if self.fns[fn_idx].is_arrow {
            self.emit_load_binding(fn_idx, "\0this")?;
        } else {
            self.fns[fn_idx].emit_op(op::LD_THIS);
        }
        self.fns[fn_idx].emit_reg_op(op::STA, this_reg);
        let brand_atom = self.atoms.intern_str(&format!("\0#c{class_id}:__brand"))?;
        self.fns[fn_idx].emit_op(op::LD_TRUE);
        self.fns[fn_idx].emit_def_method(this_reg, brand_atom, 3);
        for f in fields {
            if let Some(init) = &f.init {
                self.emit_expr(fn_idx, init)?;
            } else {
                self.fns[fn_idx].emit_op(op::LD_UNDEF);
            }
            if f.is_private {
                if let PropKey::Ident(name) = &f.key {
                    let atom = self.resolve_private_atom(f.span, name)?;
                    self.fns[fn_idx].emit_def_method(this_reg, atom, 3);
                }
            } else {
                match &f.key {
                    PropKey::Ident(n) => {
                        let atom = self.atoms.intern_str(n)?;
                        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, this_reg, atom);
                    }
                    PropKey::String(s) => {
                        let atom = self.atoms.intern_utf16(&s.0)?;
                        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, this_reg, atom);
                    }
                    PropKey::Number(n) => {
                        let val_r = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, val_r);
                        let key_r = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_number(*n, &mut self.consts)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, key_r);
                        self.fns[fn_idx].emit_reg_op(op::LDA, val_r);
                        self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, this_reg, key_r);
                        self.fns[fn_idx].free_to(val_r);
                    }
                    PropKey::Computed(e) => {
                        let val_r = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, val_r);
                        let key_r = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, e)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, key_r);
                        self.fns[fn_idx].emit_reg_op(op::LDA, val_r);
                        self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, this_reg, key_r);
                        self.fns[fn_idx].free_to(val_r);
                    }
                }
            }
        }
        self.fns[fn_idx].free_to(this_reg);
        Ok(())
    }

    fn predeclare_pattern(
        &mut self,
        fn_idx: usize,
        pat: &Pattern,
        kind: VarKind,
    ) -> Result<(), CompileError> {
        let mut names = BTreeSet::new();
        hir::collect_pattern_names(pat, &mut names);
        for name in names {
            self.check_strict_ident(
                fn_idx,
                pat.span,
                &name,
                "no se puede declarar 'eval' o 'arguments' en modo estricto",
            )?;
            let _ = self.declare_var(fn_idx, &name, kind)?;
        }
        Ok(())
    }

    fn emit_obj_prop_get_into(
        &mut self,
        fn_idx: usize,
        key: &PropKey,
        src_reg: u16,
        excl_reg: Option<u16>,
    ) -> Result<u16, CompileError> {
        let val_reg = self.fns[fn_idx].alloc_reg()?;
        match key {
            PropKey::Ident(n) => {
                let atom = self.atoms.intern_str(n)?;
                if let Some(excl) = excl_reg {
                    let k = self.consts.intern(Constant::String(atom))?;
                    self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
                    self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, excl);
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
            }
            PropKey::String(s) => {
                let atom = self.atoms.intern_utf16(&s.0)?;
                if let Some(excl) = excl_reg {
                    let k = self.consts.intern(Constant::String(atom))?;
                    self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
                    self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, excl);
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
            }
            PropKey::Number(n) => {
                let key_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_number(*n, &mut self.consts)?;
                self.fns[fn_idx].emit_reg_op(op::STA, key_reg);
                if let Some(excl) = excl_reg {
                    self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, excl);
                    self.fns[fn_idx].emit_reg_op(op::LDA, key_reg);
                }
                self.fns[fn_idx].emit_reg_op(op::GET_ELEM, src_reg);
                self.fns[fn_idx].free_to(key_reg);
            }
            PropKey::Computed(e) => {
                let key_reg = self.fns[fn_idx].alloc_reg()?;
                self.emit_expr(fn_idx, e)?;
                if let Some(excl) = excl_reg {
                    self.fns[fn_idx].emit_op(op::TO_PROP_KEY);
                    self.fns[fn_idx].emit_reg_op(op::STA, key_reg);
                    self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, excl);
                    self.fns[fn_idx].emit_reg_op(op::LDA, key_reg);
                }
                self.fns[fn_idx].emit_reg_op(op::GET_ELEM, src_reg);
                self.fns[fn_idx].free_to(key_reg);
            }
        }
        self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
        Ok(val_reg)
    }

    fn emit_pattern_bind(
        &mut self,
        fn_idx: usize,
        pat: &Pattern,
        src_reg: u16,
        kind: VarKind,
    ) -> Result<(), CompileError> {
        const MAX_CODEGEN_DEPTH: usize = 256;
        if self.pattern_depth >= MAX_CODEGEN_DEPTH {
            return Err(CompileError::recursion(pat.span));
        }
        self.pattern_depth += 1;
        let res = self.emit_pattern_bind_inner(fn_idx, pat, src_reg, kind);
        self.pattern_depth -= 1;
        res
    }

    fn emit_pattern_bind_inner(
        &mut self,
        fn_idx: usize,
        pat: &Pattern,
        src_reg: u16,
        kind: VarKind,
    ) -> Result<(), CompileError> {
        match &pat.kind {
            PatternKind::Ident(name) => {
                let b = self.declare_var(fn_idx, name, kind)?;
                self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                self.init_binding(fn_idx, name, b);
            }
            PatternKind::Array(elems) => {
                let iter_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                self.fns[fn_idx].emit_reg_op(op::FOR_OF_INIT, iter_reg);
                let has_rest = elems.iter().flatten().any(|e| e.is_rest);
                if !elems.is_empty() {
                    let try_start = self.fns[fn_idx].pc();
                    let val_reg = self.fns[fn_idx].alloc_reg()?;
                    for el in elems {
                        let Some(elem) = el else {
                            self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                            continue;
                        };
                        if elem.is_rest {
                            let rest_arr = self.fns[fn_idx].alloc_reg()?;
                            self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                            self.fns[fn_idx].emit_reg_op(op::STA, rest_arr);
                            let head = self.fns[fn_idx].pc();
                            self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                            let done = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
                            self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                            self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, rest_arr);
                            self.fns[fn_idx].emit_jump_to(op::JMP, head);
                            let end = self.fns[fn_idx].pc();
                            self.fns[fn_idx].patch_jump(done, end);
                            self.emit_pattern_bind(fn_idx, &elem.pattern, rest_arr, kind)?;
                            self.fns[fn_idx].free_to(rest_arr);
                        } else {
                            self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                            let got = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
                            self.fns[fn_idx].emit_op(op::LD_UNDEF);
                            self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
                            let got_lbl = self.fns[fn_idx].pc();
                            self.fns[fn_idx].patch_jump(got, got_lbl);
                            if let Some(def) = &elem.default {
                                let name = match &elem.pattern.kind {
                                    PatternKind::Ident(n) => Some(n.as_str()),
                                    _ => None,
                                };
                                self.emit_default_if_undef(fn_idx, val_reg, def, name)?;
                            }
                            self.emit_pattern_bind(fn_idx, &elem.pattern, val_reg, kind)?;
                        }
                    }
                    self.fns[fn_idx].free_to(val_reg);
                    let try_end = self.fns[fn_idx].pc();
                    if !has_rest {
                        self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, iter_reg);
                    }
                    let jmp_after = self.fns[fn_idx].emit_jump(op::JMP);
                    let catch_pc = self.fns[fn_idx].pc();
                    let catch_reg = self.fns[fn_idx].alloc_reg()?;
                    let ignore_reg = self.fns[fn_idx].alloc_reg()?;
                    let close_start = self.fns[fn_idx].pc();
                    self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, iter_reg);
                    let close_end = self.fns[fn_idx].pc();
                    let rethrow_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].emit_reg_op(op::LDA, catch_reg);
                    self.fns[fn_idx].emit_op(op::THROW);
                    self.fns[fn_idx].push_exception(ExceptionHandler {
                        try_start,
                        try_end,
                        handler_pc: catch_pc,
                        catch_reg,
                        kind: HandlerKind::Catch,
                    });
                    self.fns[fn_idx].push_exception(ExceptionHandler {
                        try_start: close_start,
                        try_end: close_end,
                        handler_pc: rethrow_pc,
                        catch_reg: ignore_reg,
                        kind: HandlerKind::Catch,
                    });
                    self.fns[fn_idx].free_to(catch_reg);
                    let after_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(jmp_after, after_pc);
                } else {
                    self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, iter_reg);
                }
                self.fns[fn_idx].free_to(iter_reg);
            }
            PatternKind::Object(props) => {
                self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                self.fns[fn_idx].emit_op(op::CHECK_OBJ_COERCIBLE);
                let has_rest = props.iter().any(|p| p.is_rest);
                let excl_reg = if has_rest {
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    Some(r)
                } else {
                    None
                };
                for p in props {
                    if p.is_rest {
                        let out_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_op(op::NEW_OBJ);
                        self.fns[fn_idx].emit_reg_op(op::STA, out_reg);
                        self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                        self.fns[fn_idx].emit_reg_reg(
                            op::COPY_DATA_PROPS,
                            out_reg,
                            excl_reg.unwrap_or(out_reg),
                        );
                        self.emit_pattern_bind(fn_idx, &p.value, out_reg, kind)?;
                        self.fns[fn_idx].free_to(out_reg);
                        continue;
                    }
                    let val_reg = self.emit_obj_prop_get_into(fn_idx, &p.key, src_reg, excl_reg)?;
                    if let Some(def) = &p.default {
                        let name = match &p.value.kind {
                            PatternKind::Ident(n) => Some(n.as_str()),
                            _ => None,
                        };
                        self.emit_default_if_undef(fn_idx, val_reg, def, name)?;
                    }
                    self.emit_pattern_bind(fn_idx, &p.value, val_reg, kind)?;
                    self.fns[fn_idx].free_to(val_reg);
                }
                if let Some(excl) = excl_reg {
                    self.fns[fn_idx].free_to(excl);
                }
            }
        }
        Ok(())
    }

    fn emit_default_if_undef(
        &mut self,
        fn_idx: usize,
        val_reg: u16,
        default_expr: &Expr,
        name: Option<&str>,
    ) -> Result<(), CompileError> {
        let tmp_undef = self.fns[fn_idx].alloc_reg()?;
        self.fns[fn_idx].emit_op(op::LD_UNDEF);
        self.fns[fn_idx].emit_reg_op(op::STA, tmp_undef);
        self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
        self.fns[fn_idx].emit_reg_op(op::STRICT_EQ, tmp_undef);
        let skip = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
        self.emit_expr_named(fn_idx, default_expr, name)?;
        self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
        let end = self.fns[fn_idx].pc();
        self.fns[fn_idx].patch_jump(skip, end);
        self.fns[fn_idx].free_to(tmp_undef);
        Ok(())
    }

    fn emit_expr_named(
        &mut self,
        fn_idx: usize,
        expr: &Expr,
        name: Option<&str>,
    ) -> Result<(), CompileError> {
        if let Some(n) = name {
            match &expr.kind {
                ExprKind::Function(f) if f.name.is_none() => {
                    let child = self.compile_function(fn_idx, f, 0)?;
                    self.fns[child].name_atom = self.atoms.intern_str(n)?;
                    self.emit_make_closure(fn_idx, child)?;
                    return Ok(());
                }
                ExprKind::Class(c) if c.name.is_none() => {
                    let r = self.emit_class(fn_idx, c, Some(n))?;
                    self.fns[fn_idx].emit_reg_op(op::LDA, r);
                    self.fns[fn_idx].free_to(r);
                    return Ok(());
                }
                _ => {}
            }
        }
        self.emit_expr(fn_idx, expr)
    }

    fn emit_define_computed_accessor(
        &mut self,
        fn_idx: usize,
        obj_reg: u16,
        key_expr: &Expr,
        val_reg: u16,
        acc_kind: u8,
        enumerable: bool,
    ) -> Result<(), CompileError> {
        let obj_ctor_r = self.fns[fn_idx].alloc_reg()?;
        let def_prop_r = self.fns[fn_idx].alloc_reg()?;
        let args_base = self.fns[fn_idx].alloc_contiguous(3)?;
        let a_obj = self.atoms.intern_str("Object")?;
        let a_def = self.atoms.intern_str("defineProperty")?;
        self.fns[fn_idx].emit_u16_idx_op(op::LOAD_GLOBAL, a_obj);
        self.fns[fn_idx].emit_reg_op(op::STA, obj_ctor_r);
        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_def);
        self.fns[fn_idx].emit_reg_op(op::STA, def_prop_r);
        self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
        self.fns[fn_idx].emit_reg_op(op::STA, args_base);
        self.emit_expr(fn_idx, key_expr)?;
        self.fns[fn_idx].emit_reg_op(op::STA, args_base + 1);
        let desc_r = self.fns[fn_idx].alloc_reg()?;
        self.fns[fn_idx].emit_op(op::NEW_OBJ);
        self.fns[fn_idx].emit_reg_op(op::STA, desc_r);
        let a_acc = self
            .atoms
            .intern_str(if acc_kind == 1 { "get" } else { "set" })?;
        self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_acc);
        let a_enum = self.atoms.intern_str("enumerable")?;
        let a_cfg = self.atoms.intern_str("configurable")?;
        self.fns[fn_idx].emit_op(if enumerable {
            op::LD_TRUE
        } else {
            op::LD_FALSE
        });
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_enum);
        self.fns[fn_idx].emit_op(op::LD_TRUE);
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_cfg);
        self.fns[fn_idx].emit_reg_op(op::LDA, desc_r);
        self.fns[fn_idx].emit_reg_op(op::STA, args_base + 2);
        self.fns[fn_idx].free_to(desc_r);
        self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, def_prop_r, obj_ctor_r, 3);
        self.fns[fn_idx].free_to(obj_ctor_r);
        Ok(())
    }

    fn emit_define_computed_method(
        &mut self,
        fn_idx: usize,
        obj_reg: u16,
        key_expr: &Expr,
        val_reg: u16,
    ) -> Result<(), CompileError> {
        let obj_ctor_r = self.fns[fn_idx].alloc_reg()?;
        let def_prop_r = self.fns[fn_idx].alloc_reg()?;
        let args_base = self.fns[fn_idx].alloc_contiguous(3)?;
        let a_obj = self.atoms.intern_str("Object")?;
        let a_def = self.atoms.intern_str("defineProperty")?;
        self.fns[fn_idx].emit_u16_idx_op(op::LOAD_GLOBAL, a_obj);
        self.fns[fn_idx].emit_reg_op(op::STA, obj_ctor_r);
        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_def);
        self.fns[fn_idx].emit_reg_op(op::STA, def_prop_r);
        self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
        self.fns[fn_idx].emit_reg_op(op::STA, args_base);
        self.emit_expr(fn_idx, key_expr)?;
        self.fns[fn_idx].emit_reg_op(op::STA, args_base + 1);
        let desc_r = self.fns[fn_idx].alloc_reg()?;
        self.fns[fn_idx].emit_op(op::NEW_OBJ);
        self.fns[fn_idx].emit_reg_op(op::STA, desc_r);
        let a_val = self.atoms.intern_str("value")?;
        let a_w = self.atoms.intern_str("writable")?;
        let a_e = self.atoms.intern_str("enumerable")?;
        let a_c = self.atoms.intern_str("configurable")?;
        self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_val);
        self.fns[fn_idx].emit_op(op::LD_TRUE);
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_w);
        self.fns[fn_idx].emit_op(op::LD_FALSE);
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_e);
        self.fns[fn_idx].emit_op(op::LD_TRUE);
        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, desc_r, a_c);
        self.fns[fn_idx].emit_reg_op(op::LDA, desc_r);
        self.fns[fn_idx].emit_reg_op(op::STA, args_base + 2);
        self.fns[fn_idx].free_to(desc_r);
        self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, def_prop_r, obj_ctor_r, 3);
        self.fns[fn_idx].free_to(obj_ctor_r);
        Ok(())
    }

    fn emit_stmt(
        &mut self,
        fn_idx: usize,
        stmt: &Stmt,
        is_script: bool,
    ) -> Result<(), CompileError> {
        self.record_debug(fn_idx, stmt.span);
        match &stmt.kind {
            StmtKind::Empty | StmtKind::Debugger | StmtKind::Import { .. } => {}
            StmtKind::Export(exp) => match exp {
                ExportKind::Named { decl: Some(d), .. } => self.emit_stmt(fn_idx, d, false)?,
                ExportKind::Named {
                    decl: None,
                    specifiers,
                    source: Some(src),
                } => {
                    let mod_atom = self.atoms.intern_str(src)?;
                    for (local, exported) in specifiers {
                        let exp_a = self.atoms.intern_str(exported)?;
                        let loc_a = self.atoms.intern_str(local)?;
                        self.imports.push(ModuleImport {
                            module_atom: mod_atom,
                            export_atom: loc_a,
                            local_atom: NO_ATOM,
                        });
                        self.exports.push(ModuleExport {
                            export_atom: exp_a,
                            local_atom: loc_a,
                        });
                        self.fns[fn_idx].emit_atom_atom(op::IMPORT_BINDING, mod_atom, loc_a);
                        self.fns[fn_idx].emit_u16_idx_op(op::EXPORT_BINDING, exp_a);
                    }
                }
                ExportKind::Named {
                    decl: None,
                    source: None,
                    ..
                } => {}
                ExportKind::AllFrom(src) => {
                    let mod_atom = self.atoms.intern_str(src)?;
                    let star_a = self.atoms.intern_str("*")?;
                    self.imports.push(ModuleImport {
                        module_atom: mod_atom,
                        export_atom: star_a,
                        local_atom: NO_ATOM,
                    });
                    self.fns[fn_idx].emit_atom_atom(op::IMPORT_BINDING, mod_atom, star_a);
                    self.fns[fn_idx].emit_u16_idx_op(op::EXPORT_BINDING, star_a);
                }
                ExportKind::DefaultExpr(e) => {
                    self.emit_expr(fn_idx, e)?;
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, r);
                    let da = self.atoms.intern_str("default")?;
                    self.exports.push(ModuleExport {
                        export_atom: da,
                        local_atom: da,
                    });
                    self.fns[fn_idx].emit_reg_op(op::LDA, r);
                    self.fns[fn_idx].emit_u16_idx_op(op::EXPORT_BINDING, da);
                }
                ExportKind::DefaultFn(f) => {
                    if let Some(name) = &f.name {
                        let b = self.declare_var(fn_idx, name, VarKind::Let)?;
                        let child = self.compile_function(fn_idx, f, 0)?;
                        self.emit_make_closure(fn_idx, child)?;
                        self.init_binding(fn_idx, name, b);
                    } else {
                        let child = self.compile_function(fn_idx, f, 0)?;
                        self.emit_make_closure(fn_idx, child)?;
                        let r = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, r);
                        let da = self.atoms.intern_str("default")?;
                        self.exports.push(ModuleExport {
                            export_atom: da,
                            local_atom: da,
                        });
                        self.fns[fn_idx].emit_reg_op(op::LDA, r);
                        self.fns[fn_idx].emit_u16_idx_op(op::EXPORT_BINDING, da);
                    }
                }
            },
            StmtKind::Block(stmts) => {
                self.fns[fn_idx].push_scope();
                self.predeclare_block_lexicals(fn_idx, stmts)?;
                for s in stmts {
                    if let StmtKind::FunctionDecl(f) = &s.kind
                        && let Some(name) = &f.name
                    {
                        let child = self.compile_function(fn_idx, f, 0)?;
                        self.emit_make_closure(fn_idx, child)?;
                        self.emit_store_binding(fn_idx, name)?;
                    }
                }
                for s in stmts {
                    if matches!(s.kind, StmtKind::FunctionDecl(_)) {
                        continue;
                    }
                    self.emit_stmt(fn_idx, s, false)?;
                }
                self.fns[fn_idx].pop_scope();
            }
            StmtKind::VarDecl { kind, decls } => {
                for d in decls {
                    if let PatternKind::Ident(ref name) = d.pattern.kind {
                        self.check_strict_ident(
                            fn_idx,
                            d.span,
                            name,
                            "no se puede declarar 'eval' o 'arguments' en modo estricto",
                        )?;
                        let b = self.declare_var(fn_idx, name, *kind)?;
                        if let Some(init) = &d.init {
                            self.emit_expr_named(fn_idx, init, Some(name.as_str()))?;
                            self.init_binding(fn_idx, name, b);
                        } else if *kind == VarKind::Let {
                            self.fns[fn_idx].emit_op(op::LD_UNDEF);
                            self.init_binding(fn_idx, name, b);
                        }
                    } else if let Some(init) = &d.init {
                        self.predeclare_pattern(fn_idx, &d.pattern, *kind)?;
                        self.emit_expr(fn_idx, init)?;
                        let tmp = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, tmp);
                        self.emit_pattern_bind(fn_idx, &d.pattern, tmp, *kind)?;
                        self.fns[fn_idx].free_to(tmp);
                    }
                }
            }
            StmtKind::FunctionDecl(f) => {
                if let Some(name) = &f.name {
                    let child = self.compile_function(fn_idx, f, 0)?;
                    self.emit_make_closure(fn_idx, child)?;
                    self.emit_store_binding(fn_idx, name)?;
                }
            }
            StmtKind::ClassDecl(c) => {
                let binding = if let Some(name) = &c.name {
                    Some((name.as_str(), self.declare_var(fn_idx, name, VarKind::Let)?))
                } else {
                    None
                };
                let ctor_reg = self.emit_class(fn_idx, c, None)?;
                if let Some((name, b)) = binding {
                    self.fns[fn_idx].emit_reg_op(op::LDA, ctor_reg);
                    self.init_binding(fn_idx, name, b);
                }
                self.fns[fn_idx].free_to(ctor_reg);
            }
            StmtKind::Expr(e) => {
                if is_script {
                    self.emit_expr(fn_idx, e)?
                } else {
                    self.emit_discarded(fn_idx, e)?
                }
                if is_script && let Some(r) = self.fns[fn_idx].script_result_reg {
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                }
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                if self.optimize
                    && let Some(cv) = try_eval_const_expr(cond, 0)
                {
                    if cv.to_bool() {
                        if !else_branch.as_deref().is_some_and(stmt_has_hoisted) {
                            self.emit_stmt(fn_idx, then_branch, is_script)?;
                            return Ok(());
                        }
                    } else if !stmt_has_hoisted(then_branch) {
                        if let Some(else_b) = else_branch {
                            self.emit_stmt(fn_idx, else_b, is_script)?;
                        }
                        return Ok(());
                    }
                }
                let jmp_else = self.emit_false_branch(fn_idx, cond)?;
                self.emit_stmt(fn_idx, then_branch, is_script)?;
                if let Some(else_b) = else_branch {
                    let jmp_end = self.fns[fn_idx].emit_jump(op::JMP);
                    let else_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(jmp_else, else_pc);
                    self.emit_stmt(fn_idx, else_b, is_script)?;
                    let end_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(jmp_end, end_pc);
                } else {
                    let end_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(jmp_else, end_pc);
                }
            }
            StmtKind::While { cond, body } => {
                let labels = core::mem::take(&mut self.fns[fn_idx].pending_labels);
                let head = self.fns[fn_idx].pc();
                self.fns[fn_idx].loops.push(LoopCtx {
                    labels,
                    breaks: Vec::new(),
                    continues: Vec::new(),
                    is_switch: false,
                    is_block: false,
                });
                let exit = self.emit_false_branch(fn_idx, cond)?;
                self.emit_stmt(fn_idx, body, false)?;
                let ctx = self.fns[fn_idx].loops.pop();
                if let Some(c) = &ctx {
                    for p in &c.continues {
                        self.fns[fn_idx].patch_jump(*p, head);
                    }
                }
                self.fns[fn_idx].emit_jump_to(op::JMP, head);
                let end = self.fns[fn_idx].pc();
                self.fns[fn_idx].patch_jump(exit, end);
                if let Some(c) = &ctx {
                    for p in &c.breaks {
                        self.fns[fn_idx].patch_jump(*p, end);
                    }
                }
            }
            StmtKind::DoWhile { body, cond } => {
                let labels = core::mem::take(&mut self.fns[fn_idx].pending_labels);
                let head = self.fns[fn_idx].pc();
                self.fns[fn_idx].loops.push(LoopCtx {
                    labels,
                    breaks: Vec::new(),
                    continues: Vec::new(),
                    is_switch: false,
                    is_block: false,
                });
                self.emit_stmt(fn_idx, body, false)?;
                let cond_pc = self.fns[fn_idx].pc();
                self.emit_expr(fn_idx, cond)?;
                self.fns[fn_idx].emit_jump_to(op::JMP_TRUE, head);
                let end = self.fns[fn_idx].pc();
                if let Some(c) = self.fns[fn_idx].loops.pop() {
                    for p in c.continues {
                        self.fns[fn_idx].patch_jump(p, cond_pc);
                    }
                    for p in c.breaks {
                        self.fns[fn_idx].patch_jump(p, end);
                    }
                }
            }
            StmtKind::For {
                init,
                cond,
                update,
                body,
            } => {
                let labels = core::mem::take(&mut self.fns[fn_idx].pending_labels);
                self.fns[fn_idx].push_scope();
                let mut captured_cells = Vec::new();
                if let Some(init) = init {
                    match init {
                        ForInit::Var { kind, decls } => {
                            let mut lex_names = BTreeSet::new();
                            if matches!(kind, VarKind::Let | VarKind::Const) {
                                for d in decls {
                                    hir::collect_pattern_names(&d.pattern, &mut lex_names);
                                }
                                for n in &lex_names {
                                    let _ = self.declare_var(fn_idx, n, *kind)?;
                                }
                            }
                            for d in decls {
                                if let PatternKind::Ident(ref name) = d.pattern.kind {
                                    let b = self.declare_var(fn_idx, name, *kind)?;
                                    if let Some(e) = &d.init {
                                        self.emit_expr(fn_idx, e)?;
                                        self.init_binding(fn_idx, name, b);
                                    } else if *kind == VarKind::Let {
                                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                                        self.init_binding(fn_idx, name, b);
                                    }
                                } else if let Some(e) = &d.init {
                                    self.predeclare_pattern(fn_idx, &d.pattern, *kind)?;
                                    self.emit_expr(fn_idx, e)?;
                                    let tmp = self.fns[fn_idx].alloc_reg()?;
                                    self.fns[fn_idx].emit_reg_op(op::STA, tmp);
                                    self.emit_pattern_bind(fn_idx, &d.pattern, tmp, *kind)?;
                                    self.fns[fn_idx].free_to(tmp);
                                }
                            }
                            if let Some(scope) = self.fns[fn_idx].scopes.last() {
                                for n in lex_names {
                                    if let Some(Binding::Cell(r)) = scope.bindings.get(&n) {
                                        captured_cells.push(*r);
                                    }
                                }
                            }
                        }
                        ForInit::Expr(e) => {
                            self.emit_expr(fn_idx, e)?;
                        }
                    }
                }
                for &r in &captured_cells {
                    self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, r);
                    self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, r);
                }
                let head = self.fns[fn_idx].pc();
                self.fns[fn_idx].loops.push(LoopCtx {
                    labels,
                    breaks: Vec::new(),
                    continues: Vec::new(),
                    is_switch: false,
                    is_block: false,
                });
                let exit = if let Some(c) = cond {
                    Some(self.emit_false_branch(fn_idx, c)?)
                } else {
                    None
                };
                self.emit_stmt(fn_idx, body, false)?;
                let cont_pc = self.fns[fn_idx].pc();
                for &r in &captured_cells {
                    self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, r);
                    self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, r);
                }
                if let Some(u) = update {
                    self.emit_discarded(fn_idx, u)?;
                }
                self.fns[fn_idx].emit_jump_to(op::JMP, head);
                let end = self.fns[fn_idx].pc();
                if let Some(e) = exit {
                    self.fns[fn_idx].patch_jump(e, end);
                }
                if let Some(ctx) = self.fns[fn_idx].loops.pop() {
                    for p in ctx.continues {
                        self.fns[fn_idx].patch_jump(p, cont_pc);
                    }
                    for p in ctx.breaks {
                        self.fns[fn_idx].patch_jump(p, end);
                    }
                }
                self.fns[fn_idx].pop_scope();
            }
            StmtKind::ForIn { left, right, body } => {
                self.emit_for_in_of(fn_idx, left, right, body, false, false)?;
            }
            StmtKind::ForOf {
                left,
                right,
                body,
                is_await,
            } => {
                self.emit_for_in_of(fn_idx, left, right, body, true, *is_await)?;
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                let labels = core::mem::take(&mut self.fns[fn_idx].pending_labels);
                let disc_reg = self.fns[fn_idx].alloc_reg()?;
                self.emit_expr(fn_idx, discriminant)?;
                self.fns[fn_idx].emit_reg_op(op::STA, disc_reg);
                self.fns[fn_idx].loops.push(LoopCtx {
                    labels,
                    breaks: Vec::new(),
                    continues: Vec::new(),
                    is_switch: true,
                    is_block: false,
                });
                self.fns[fn_idx].push_scope();
                for c in cases {
                    self.predeclare_block_lexicals(fn_idx, &c.consequent)?;
                }
                let mut case_jumps = Vec::new();
                let mut default_idx = None;
                for (i, c) in cases.iter().enumerate() {
                    if let Some(test) = &c.test {
                        self.emit_expr(fn_idx, test)?;
                        self.fns[fn_idx].emit_reg_op(op::STRICT_EQ, disc_reg);
                        let p = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
                        case_jumps.push((i, p));
                    } else {
                        default_idx = Some(i);
                    }
                }
                let default_jmp = self.fns[fn_idx].emit_jump(op::JMP);
                let mut case_pcs = Vec::with_capacity(cases.len());
                for c in cases {
                    case_pcs.push(self.fns[fn_idx].pc());
                    for s in &c.consequent {
                        self.emit_stmt(fn_idx, s, false)?;
                    }
                }
                self.fns[fn_idx].pop_scope();
                let end = self.fns[fn_idx].pc();
                for (i, p) in case_jumps {
                    self.fns[fn_idx].patch_jump(p, case_pcs[i]);
                }
                let d_target = default_idx.map(|i| case_pcs[i]).unwrap_or(end);
                self.fns[fn_idx].patch_jump(default_jmp, d_target);
                if let Some(ctx) = self.fns[fn_idx].loops.pop() {
                    for p in ctx.breaks {
                        self.fns[fn_idx].patch_jump(p, end);
                    }
                }
                self.fns[fn_idx].free_to(disc_reg);
            }
            StmtKind::Try {
                block,
                catch,
                finally,
            } => {
                let catch_reg = self.fns[fn_idx].alloc_reg()?;
                let loop_depth = self.fns[fn_idx].loops.len();
                let try_start = self.fns[fn_idx].pc();
                if let Some(fin) = finally {
                    self.fns[fn_idx].active_finally.push(FinallyEntry {
                        body: fin.clone(),
                        loop_depth,
                        close_iter_reg: None,
                    });
                }
                self.fns[fn_idx].push_scope();
                self.predeclare_block_lexicals(fn_idx, block)?;
                for s in block {
                    self.emit_stmt(fn_idx, s, is_script)?;
                }
                self.fns[fn_idx].pop_scope();
                let try_end = self.fns[fn_idx].pc();
                let jmp_after_try = self.fns[fn_idx].emit_jump(op::JMP);

                let catch_pc = if let Some(c) = catch {
                    let h_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].push_scope();
                    if let Some(p) = &c.param {
                        self.predeclare_pattern(fn_idx, p, VarKind::Let)?;
                        self.emit_pattern_bind(fn_idx, p, catch_reg, VarKind::Let)?;
                    }
                    self.predeclare_block_lexicals(fn_idx, &c.body)?;
                    for s in &c.body {
                        self.emit_stmt(fn_idx, s, is_script)?;
                    }
                    self.fns[fn_idx].pop_scope();
                    Some(h_pc)
                } else {
                    None
                };
                if finally.is_some() {
                    self.fns[fn_idx].active_finally.pop();
                }
                let after_catch_pc = self.fns[fn_idx].pc();
                self.fns[fn_idx].patch_jump(jmp_after_try, after_catch_pc);

                if let Some(fin) = finally {
                    let jmp_fin_normal = self.fns[fn_idx].emit_jump(op::JMP);
                    let fin_exc_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].emit_jump_to(op::ENTER_FINALLY, fin_exc_pc + 5);
                    let fin_body_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(jmp_fin_normal, fin_body_pc);
                    self.fns[fn_idx].push_scope();
                    self.predeclare_block_lexicals(fn_idx, fin)?;
                    for s in fin {
                        self.emit_stmt(fn_idx, s, is_script)?;
                    }
                    self.fns[fn_idx].pop_scope();
                    self.fns[fn_idx].emit_op(op::END_FINALLY);

                    // Primero el handler catch interno, luego el finally externo.
                    if let Some(cp) = catch_pc {
                        self.fns[fn_idx].push_exception(ExceptionHandler {
                            try_start,
                            try_end,
                            handler_pc: cp,
                            catch_reg,
                            kind: HandlerKind::Catch,
                        });
                    }
                    self.fns[fn_idx].push_exception(ExceptionHandler {
                        try_start,
                        try_end: after_catch_pc,
                        handler_pc: fin_exc_pc,
                        catch_reg,
                        kind: HandlerKind::Finally,
                    });
                } else if let Some(cp) = catch_pc {
                    self.fns[fn_idx].push_exception(ExceptionHandler {
                        try_start,
                        try_end,
                        handler_pc: cp,
                        catch_reg,
                        kind: HandlerKind::Catch,
                    });
                }
                self.fns[fn_idx].free_to(catch_reg);
            }
            StmtKind::Throw(e) => {
                self.emit_expr(fn_idx, e)?;
                self.fns[fn_idx].emit_op(op::THROW);
            }
            StmtKind::Return(opt) => {
                if let Some(e) = opt {
                    self.emit_expr(fn_idx, e)?;
                } else {
                    self.fns[fn_idx].emit_op(op::LD_UNDEF);
                }
                if !self.fns[fn_idx].active_finally.is_empty() {
                    let ret_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, ret_reg);
                    let saved = core::mem::take(&mut self.fns[fn_idx].active_finally);
                    for entry in saved.iter().rev() {
                        if let Some(ir) = entry.close_iter_reg {
                            self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, ir);
                        } else {
                            self.fns[fn_idx].push_scope();
                            for s in &entry.body {
                                self.emit_stmt(fn_idx, s, false)?;
                            }
                            self.fns[fn_idx].pop_scope();
                        }
                    }
                    self.fns[fn_idx].active_finally = saved;
                    self.fns[fn_idx].emit_reg_op(op::LDA, ret_reg);
                }
                self.emit_derived_ret_load(fn_idx)?;
                self.fns[fn_idx].emit_op(op::RET);
            }
            StmtKind::Break(label) => {
                let target_idx = self.fns[fn_idx].loops.iter().rposition(|ctx| {
                    if let Some(l) = label {
                        ctx.labels.iter().any(|lbl| lbl == l)
                    } else {
                        !ctx.is_block
                    }
                });
                let Some(tidx) = target_idx else {
                    return Err(CompileError::syntax(
                        stmt.span,
                        "destino de break no encontrado",
                    ));
                };
                let min_depth = tidx + 1;
                self.emit_pending_finally_down_to(fn_idx, min_depth, true)?;
                let patch = self.fns[fn_idx].emit_jump(op::JMP);
                self.fns[fn_idx].loops[tidx].breaks.push(patch);
            }
            StmtKind::Continue(label) => {
                let target_idx = self.fns[fn_idx].loops.iter().rposition(|ctx| {
                    if ctx.is_switch || ctx.is_block {
                        return false;
                    }
                    if let Some(l) = label {
                        ctx.labels.iter().any(|lbl| lbl == l)
                    } else {
                        true
                    }
                });
                let Some(tidx) = target_idx else {
                    return Err(CompileError::syntax(
                        stmt.span,
                        "destino de continue no encontrado",
                    ));
                };
                let min_depth = tidx + 1;
                self.emit_pending_finally_down_to(fn_idx, min_depth, false)?;
                let patch = self.fns[fn_idx].emit_jump(op::JMP);
                self.fns[fn_idx].loops[tidx].continues.push(patch);
            }
            StmtKind::Labeled { label, body } => {
                if is_loop_or_switch(body) {
                    self.fns[fn_idx].pending_labels.push(label.clone());
                    self.emit_stmt(fn_idx, body, is_script)?;
                } else {
                    let mut labels = core::mem::take(&mut self.fns[fn_idx].pending_labels);
                    labels.push(label.clone());
                    self.fns[fn_idx].loops.push(LoopCtx {
                        labels,
                        breaks: Vec::new(),
                        continues: Vec::new(),
                        is_switch: false,
                        is_block: true,
                    });
                    self.emit_stmt(fn_idx, body, is_script)?;
                    let end = self.fns[fn_idx].pc();
                    if let Some(ctx) = self.fns[fn_idx].loops.pop() {
                        for p in ctx.breaks {
                            self.fns[fn_idx].patch_jump(p, end);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn emit_pending_finally_down_to(
        &mut self,
        fn_idx: usize,
        min_loop_depth: usize,
        is_break: bool,
    ) -> Result<(), CompileError> {
        let mut to_run = Vec::new();
        let saved = core::mem::take(&mut self.fns[fn_idx].active_finally);
        for entry in saved.iter().rev() {
            if let Some(ir) = entry.close_iter_reg {
                let threshold = if is_break {
                    min_loop_depth.saturating_sub(1)
                } else {
                    min_loop_depth
                };
                if entry.loop_depth >= threshold {
                    to_run.push((Some(ir), Vec::new()));
                }
            } else if entry.loop_depth >= min_loop_depth {
                to_run.push((None, entry.body.clone()));
            }
        }
        for (close_reg, body) in to_run {
            if let Some(ir) = close_reg {
                self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, ir);
            } else {
                self.fns[fn_idx].push_scope();
                for s in &body {
                    self.emit_stmt(fn_idx, s, false)?;
                }
                self.fns[fn_idx].pop_scope();
            }
        }
        self.fns[fn_idx].active_finally = saved;
        Ok(())
    }

    fn emit_class(
        &mut self,
        fn_idx: usize,
        c: &ClassDef,
        default_name: Option<&str>,
    ) -> Result<u16, CompileError> {
        let class_id = self.next_class_id;
        self.next_class_id += 1;
        let mut pmap = FxHashMap::default();
        for f in &c.fields {
            if f.is_private
                && let PropKey::Ident(name) = &f.key
            {
                pmap.insert(name.clone(), format!("\0#c{class_id}:{name}"));
            }
        }
        for m in &c.methods {
            if m.is_private
                && let PropKey::Ident(name) = &m.key
            {
                pmap.insert(name.clone(), format!("\0#c{class_id}:{name}"));
            }
        }
        self.private_scopes.push((class_id, pmap));

        let has_super = c.super_class.is_some();
        let mut super_cell_opt = None;
        let mut super_proto_cell_opt = None;
        if let Some(sup) = &c.super_class {
            let proto_atom = self.atoms.intern_str("prototype")?;
            self.fns[fn_idx].push_scope();
            let super_cell = self.fns[fn_idx].alloc_reg()?;
            let super_proto_cell = self.fns[fn_idx].alloc_reg()?;
            self.emit_expr(fn_idx, sup)?;
            self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, super_cell);
            self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, super_cell);
            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, proto_atom);
            self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, super_proto_cell);
            if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                scope
                    .bindings
                    .insert(String::from("\0super"), Binding::Cell(super_cell));
                scope.bindings.insert(
                    String::from("\0super_proto"),
                    Binding::Cell(super_proto_cell),
                );
            }
            super_cell_opt = Some(super_cell);
            super_proto_cell_opt = Some(super_proto_cell);
        }

        let instance_fields_raw: Vec<ClassField> =
            c.fields.iter().filter(|f| !f.is_static).cloned().collect();
        let ctor_reg = self.fns[fn_idx].alloc_reg()?;
        let class_cell = if let Some(name) = &c.name {
            let cell = self.fns[fn_idx].alloc_reg()?;
            self.fns[fn_idx].push_scope();
            self.fns[fn_idx].emit_op(op::LD_UNDEF);
            self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, cell);
            if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                scope.bindings.insert(name.clone(), Binding::Cell(cell));
                scope.consts.insert(name.clone());
            }
            Some(cell)
        } else {
            None
        };
        let mut instance_fields = instance_fields_raw;
        let mut static_fields: Vec<ClassField> =
            c.fields.iter().filter(|f| f.is_static).cloned().collect();
        let has_computed_field_key = c
            .fields
            .iter()
            .any(|f| !f.is_private && matches!(f.key, PropKey::Computed(_)));
        if has_computed_field_key {
            self.fns[fn_idx].push_scope();
            let mut key_idx = 0usize;
            for f in instance_fields.iter_mut().chain(static_fields.iter_mut()) {
                if !f.is_private
                    && let PropKey::Computed(expr) = &f.key
                {
                    self.emit_expr(fn_idx, expr)?;
                    self.fns[fn_idx].emit_op(op::TO_PROP_KEY);
                    let key_cell = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, key_cell);
                    let synth = format!("\0#c{class_id}:fk{key_idx}");
                    key_idx += 1;
                    if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                        scope
                            .bindings
                            .insert(synth.clone(), Binding::Cell(key_cell));
                        scope.consts.insert(synth.clone());
                    }
                    f.key = PropKey::Computed(Box::new(Expr {
                        kind: ExprKind::Ident(synth),
                        span: f.span,
                    }));
                }
            }
        }
        let ctor_fn = c.methods.iter().find(|m| m.is_constructor);
        let prev_super_binding = self.super_binding;
        self.super_binding = "\0super_proto";
        let ctor_flags = if has_super {
            fn_flags::CONSTRUCTOR | fn_flags::DERIVED_CTOR
        } else {
            fn_flags::CONSTRUCTOR
        };
        let ctor_idx = if let Some(m) = ctor_fn {
            let idx = self.compile_function_with_fields(
                fn_idx,
                &m.func,
                ctor_flags,
                Some((class_id, &instance_fields)),
                has_super,
            )?;
            if self.fns[idx].name_atom == NO_ATOM
                && let Some(cname) = c.name.as_deref().or(default_name)
            {
                self.fns[idx].name_atom = self.atoms.intern_str(cname)?;
            }
            idx
        } else {
            let default_body = if has_super {
                vec![Stmt {
                    span: c.span,
                    kind: StmtKind::Expr(Expr {
                        span: c.span,
                        kind: ExprKind::SuperCall {
                            args: vec![CallArg {
                                is_spread: true,
                                expr: Expr {
                                    span: c.span,
                                    kind: ExprKind::Ident(String::from("__negu_super_args")),
                                },
                            }],
                        },
                    }),
                }]
            } else {
                Vec::new()
            };
            let default_params = if has_super {
                vec![Param {
                    pattern: Pattern {
                        span: c.span,
                        kind: PatternKind::Ident(String::from("__negu_super_args")),
                    },
                    default: None,
                    is_rest: true,
                    span: c.span,
                }]
            } else {
                Vec::new()
            };
            let empty = Function {
                name: c.name.clone().or_else(|| default_name.map(String::from)),
                params: default_params,
                body: default_body,
                is_arrow: false,
                is_expr_body: false,
                is_generator: false,
                is_async: false,
                strict: true,
                span: c.span,
            };
            self.compile_function_with_fields(
                fn_idx,
                &empty,
                ctor_flags,
                Some((class_id, &instance_fields)),
                has_super,
            )?
        };
        self.emit_make_closure(fn_idx, ctor_idx)?;
        self.fns[fn_idx].emit_reg_op(op::STA, ctor_reg);
        if let Some(cell) = class_cell {
            self.fns[fn_idx].emit_reg_op(op::STORE_CELL, cell);
        }

        let proto_reg = self.fns[fn_idx].alloc_reg()?;
        let proto_atom = self.atoms.intern_str("prototype")?;
        self.fns[fn_idx].emit_reg_op(op::LDA, ctor_reg);
        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, proto_atom);
        self.fns[fn_idx].emit_reg_op(op::STA, proto_reg);

        if let (Some(super_cell), Some(super_proto_cell)) = (super_cell_opt, super_proto_cell_opt) {
            self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, super_proto_cell);
            self.fns[fn_idx].emit_reg_op(op::SET_PROTO, proto_reg);
            self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, super_cell);
            self.fns[fn_idx].emit_reg_op(op::SET_PROTO, ctor_reg);
        }

        // Brand estático para métodos/campos privados estáticos.
        let sbrand = self.atoms.intern_str(&format!("\0#c{class_id}:__brand"))?;
        self.fns[fn_idx].emit_op(op::LD_TRUE);
        self.fns[fn_idx].emit_def_method(ctor_reg, sbrand, 3);

        for m in &c.methods {
            if m.is_constructor {
                continue;
            }
            let target = if m.is_static { ctor_reg } else { proto_reg };
            self.super_binding = if m.is_static {
                "\0super"
            } else {
                "\0super_proto"
            };
            let midx = self.compile_function(fn_idx, &m.func, fn_flags::METHOD)?;
            self.emit_make_closure(fn_idx, midx)?;
            if m.is_private {
                if let PropKey::Ident(n) = &m.key {
                    let atom = self.resolve_private_atom(m.span, n)?;
                    let flag = match m.accessor_kind {
                        1 => 4,
                        2 => 5,
                        _ => 3,
                    };
                    self.fns[fn_idx].emit_def_method(target, atom, flag);
                }
            } else if m.accessor_kind == 1 || m.accessor_kind == 2 {
                let flag = if m.accessor_kind == 1 { 4 } else { 5 };
                match &m.key {
                    PropKey::Ident(n) => {
                        let atom = self.atoms.intern_str(n)?;
                        self.fns[fn_idx].emit_def_method(target, atom, flag);
                    }
                    PropKey::String(s) => {
                        let atom = self.atoms.intern_utf16(&s.0)?;
                        self.fns[fn_idx].emit_def_method(target, atom, flag);
                    }
                    PropKey::Number(n) => {
                        let s = if *n == 0.0 {
                            String::from("0")
                        } else {
                            format!("{n}")
                        };
                        let atom = self.atoms.intern_str(&s)?;
                        self.fns[fn_idx].emit_def_method(target, atom, flag);
                    }
                    PropKey::Computed(ke) => {
                        let v_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, v_reg);
                        self.emit_define_computed_accessor(
                            fn_idx,
                            target,
                            ke,
                            v_reg,
                            m.accessor_kind,
                            false,
                        )?;
                        self.fns[fn_idx].free_to(v_reg);
                    }
                }
            } else {
                match &m.key {
                    PropKey::Ident(n) => {
                        let atom = self.atoms.intern_str(n)?;
                        self.fns[fn_idx].emit_def_method(target, atom, 6);
                    }
                    PropKey::String(s) => {
                        let atom = self.atoms.intern_utf16(&s.0)?;
                        self.fns[fn_idx].emit_def_method(target, atom, 6);
                    }
                    PropKey::Number(n) => {
                        let s = if *n == 0.0 {
                            String::from("0")
                        } else {
                            format!("{n}")
                        };
                        let atom = self.atoms.intern_str(&s)?;
                        self.fns[fn_idx].emit_def_method(target, atom, 6);
                    }
                    PropKey::Computed(e) => {
                        let v_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, v_reg);
                        self.emit_define_computed_method(fn_idx, target, e, v_reg)?;
                        self.fns[fn_idx].free_to(v_reg);
                    }
                }
            }
        }
        self.fns[fn_idx].free_to(proto_reg);

        let prev_static_this = self.static_this_reg.replace(ctor_reg);
        self.super_binding = "\0super";
        self.fns[fn_idx].push_scope();
        let static_this_cell = self.fns[fn_idx].alloc_reg()?;
        self.fns[fn_idx].emit_reg_op(op::LDA, ctor_reg);
        self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, static_this_cell);
        if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
            scope
                .bindings
                .insert(String::from("\0this"), Binding::Cell(static_this_cell));
        }
        for f in &static_fields {
            if let Some(init) = &f.init {
                self.emit_expr(fn_idx, init)?;
            } else {
                self.fns[fn_idx].emit_op(op::LD_UNDEF);
            }
            if f.is_private {
                if let PropKey::Ident(n) = &f.key {
                    let atom = self.resolve_private_atom(f.span, n)?;
                    self.fns[fn_idx].emit_def_method(ctor_reg, atom, 3);
                }
            } else {
                match &f.key {
                    PropKey::Ident(n) => {
                        let atom = self.atoms.intern_str(n)?;
                        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, ctor_reg, atom);
                    }
                    PropKey::String(s) => {
                        let atom = self.atoms.intern_utf16(&s.0)?;
                        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, ctor_reg, atom);
                    }
                    PropKey::Number(n) => {
                        let v_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, v_reg);
                        let k_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_number(*n, &mut self.consts)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, k_reg);
                        self.fns[fn_idx].emit_reg_op(op::LDA, v_reg);
                        self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, ctor_reg, k_reg);
                        self.fns[fn_idx].free_to(v_reg);
                    }
                    PropKey::Computed(e) => {
                        let v_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::STA, v_reg);
                        let k_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, e)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, k_reg);
                        self.fns[fn_idx].emit_reg_op(op::LDA, v_reg);
                        self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, ctor_reg, k_reg);
                        self.fns[fn_idx].free_to(v_reg);
                    }
                }
            }
        }
        for blk in &c.static_blocks {
            self.fns[fn_idx].push_scope();
            let prev_is_script = self.fns[fn_idx].is_script;
            let prev_var_base = self.fns[fn_idx].var_scope_base;
            self.fns[fn_idx].is_script = false;
            self.fns[fn_idx].var_scope_base = self.fns[fn_idx].scopes.len() - 1;
            self.emit_script_or_fn_body(fn_idx, blk, false)?;
            self.fns[fn_idx].var_scope_base = prev_var_base;
            self.fns[fn_idx].is_script = prev_is_script;
            self.fns[fn_idx].pop_scope();
        }
        self.fns[fn_idx].free_to(static_this_cell);
        self.fns[fn_idx].pop_scope();
        if has_computed_field_key {
            self.fns[fn_idx].pop_scope();
        }
        if class_cell.is_some() {
            self.fns[fn_idx].pop_scope();
        }
        self.static_this_reg = prev_static_this;
        self.super_binding = prev_super_binding;
        if has_super {
            self.fns[fn_idx].pop_scope();
        }
        self.private_scopes.pop();
        Ok(ctor_reg)
    }

    fn emit_discarded(&mut self, fn_idx: usize, expr: &Expr) -> Result<(), CompileError> {
        if let ExprKind::Update {
            op: up,
            prefix: false,
            arg,
        } = &expr.kind
            && let ExprKind::Ident(name) = &arg.kind
        {
            self.check_strict_ident(
                fn_idx,
                arg.span,
                name,
                "no se puede modificar 'eval' o 'arguments' en modo estricto",
            )?;
            self.emit_load_binding(fn_idx, name)?;
            let fb = &mut self.fns[fn_idx];
            let reg = fb.alloc_reg()?;
            fb.emit_reg_op(
                if *up == UpdateOp::Inc {
                    op::INC
                } else {
                    op::DEC
                },
                reg,
            );
            fb.free_to(reg);
            return self.emit_store_binding(fn_idx, name);
        }
        self.emit_expr(fn_idx, expr)
    }
    fn stable_lhs(&self, idx: usize, left: &Expr, right: &Expr) -> Option<u16> {
        let ExprKind::Ident(name) = &left.kind else {
            return None;
        };
        let (Binding::Local(reg), false, _) = self.fns[idx].lookup_local(name)? else {
            return None;
        };
        match &right.kind {
            ExprKind::Number(_) | ExprKind::Null | ExprKind::Undefined | ExprKind::Bool(_) => {
                Some(reg)
            }
            ExprKind::Ident(rhs)
                if matches!(
                    self.fns[idx].lookup_local(rhs),
                    Some((Binding::Local(_), false, _))
                ) =>
            {
                Some(reg)
            }
            _ => None,
        }
    }

    fn emit_false_branch(&mut self, idx: usize, expr: &Expr) -> Result<usize, CompileError> {
        if let ExprKind::Binary { op, left, right } = &expr.kind
            && let Some(code) = match op {
                BinaryOp::Lt => Some(op::LT_JMP_FALSE),
                BinaryOp::Le => Some(op::LE_JMP_FALSE),
                BinaryOp::Gt => Some(op::GT_JMP_FALSE),
                BinaryOp::Ge => Some(op::GE_JMP_FALSE),
                _ => None,
            }
        {
            let mark = self.fns[idx].next_reg;
            let tmp = if let Some(r) = self.stable_lhs(idx, left, right) {
                r
            } else {
                self.emit_expr(idx, left)?;
                let r = self.fns[idx].alloc_reg()?;
                self.fns[idx].emit_reg_op(op::STA, r);
                r
            };
            self.emit_expr(idx, right)?;
            let f = &mut self.fns[idx];
            f.emit_reg_op(code, tmp);
            f.free_to(mark);
            f.clear_peephole();
            let patch = f.code.len();
            f.code.extend_from_slice(&[0; 4]);
            return Ok(patch);
        }
        self.emit_expr(idx, expr)?;
        Ok(self.fns[idx].emit_jump(op::JMP_FALSE))
    }

    fn emit_const_val(&mut self, fn_idx: usize, cv: ConstVal) -> Result<(), CompileError> {
        match cv {
            ConstVal::Undefined => self.fns[fn_idx].emit_op(op::LD_UNDEF),
            ConstVal::Null => self.fns[fn_idx].emit_op(op::LD_NULL),
            ConstVal::Bool(b) => {
                self.fns[fn_idx].emit_op(if b { op::LD_TRUE } else { op::LD_FALSE })
            }
            ConstVal::Number(n) => self.fns[fn_idx].emit_number(n, &mut self.consts)?,
            ConstVal::String(u) => {
                let atom = self.atoms.intern_utf16(&u)?;
                let k = self.consts.intern(Constant::String(atom))?;
                self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
            }
        }
        Ok(())
    }

    fn emit_expr(&mut self, fn_idx: usize, expr: &Expr) -> Result<(), CompileError> {
        const MAX_CODEGEN_DEPTH: usize = 256;
        if self.expr_depth >= MAX_CODEGEN_DEPTH {
            return Err(CompileError::recursion(expr.span));
        }
        if self.optimize
            && matches!(
                expr.kind,
                ExprKind::Unary { .. }
                    | ExprKind::Binary { .. }
                    | ExprKind::Logical { .. }
                    | ExprKind::Conditional { .. }
            )
            && let Some(cv) = try_eval_const_expr(expr, 0)
        {
            return self.emit_const_val(fn_idx, cv);
        }
        self.expr_depth += 1;
        let res = self.emit_expr_inner(fn_idx, expr);
        self.expr_depth -= 1;
        res
    }

    fn emit_expr_inner(&mut self, fn_idx: usize, expr: &Expr) -> Result<(), CompileError> {
        match &expr.kind {
            ExprKind::Undefined => self.fns[fn_idx].emit_op(op::LD_UNDEF),
            ExprKind::Null => self.fns[fn_idx].emit_op(op::LD_NULL),
            ExprKind::Bool(true) => self.fns[fn_idx].emit_op(op::LD_TRUE),
            ExprKind::Bool(false) => self.fns[fn_idx].emit_op(op::LD_FALSE),
            ExprKind::This => {
                if let Some(r) = self.static_this_reg {
                    self.fns[fn_idx].emit_reg_op(op::LDA, r);
                } else if self.fns[fn_idx].is_arrow {
                    self.emit_load_binding(fn_idx, "\0this")?;
                } else if (self.fns[fn_idx].flags & fn_flags::DERIVED_CTOR) != 0
                    && let Some(Binding::Cell(c)) = self.fns[fn_idx]
                        .scopes
                        .first()
                        .and_then(|s| s.bindings.get("\0this").copied())
                {
                    self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, c);
                } else {
                    self.fns[fn_idx].emit_op(op::LD_THIS);
                }
            }
            ExprKind::NewTarget => {
                if self.fns[fn_idx].is_arrow {
                    self.emit_load_binding(fn_idx, "\0new_target")?;
                } else {
                    self.fns[fn_idx].emit_op(op::LD_NEW_TARGET);
                }
            }
            ExprKind::SuperCall { args } => {
                let nt_reg = self.fns[fn_idx].alloc_reg()?;
                if self.fns[fn_idx].is_arrow {
                    self.emit_load_binding(fn_idx, "\0new_target")?;
                } else {
                    self.fns[fn_idx].emit_op(op::LD_NEW_TARGET);
                }
                self.fns[fn_idx].emit_reg_op(op::STA, nt_reg);
                let callee_reg = self.fns[fn_idx].alloc_reg()?;
                self.emit_load_binding(fn_idx, "\0super")?;
                self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                if args.iter().any(|a| a.is_spread) {
                    let arr_reg = self.emit_args_array(fn_idx, args)?;
                    self.fns[fn_idx].emit_reg_op(op::LDA, nt_reg);
                    self.fns[fn_idx].emit_reg_reg(op::SUPER_CALL_SPREAD, callee_reg, arr_reg);
                } else {
                    let argc = u16::try_from(args.len())
                        .map_err(|_| CompileError::resource(expr.span, "demasiados argumentos"))?;
                    let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                    for (i, a) in args.iter().enumerate() {
                        self.emit_expr(fn_idx, &a.expr)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                    }
                    self.fns[fn_idx].emit_reg_reg_cnt(op::SUPER_CALL, callee_reg, nt_reg, argc);
                }
                if self.fns[fn_idx].is_arrow {
                    let ret_r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, ret_r);
                    self.emit_store_binding(fn_idx, "\0this")?;
                    self.fns[fn_idx].emit_reg_op(op::LDA, ret_r);
                    self.fns[fn_idx].free_to(ret_r);
                } else if let Some(Binding::Cell(this_cell)) = self.fns[fn_idx]
                    .scopes
                    .first()
                    .and_then(|s| s.bindings.get("\0this").copied())
                {
                    let ret_r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, ret_r);
                    self.fns[fn_idx].emit_op(op::LD_THIS);
                    self.fns[fn_idx].emit_reg_op(op::STORE_CELL, this_cell);
                    self.fns[fn_idx].emit_reg_op(op::LDA, ret_r);
                    self.fns[fn_idx].free_to(ret_r);
                }
                if let Some((cid, fields)) = self.pending_ctor_fields.clone() {
                    let ret_r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, ret_r);
                    self.emit_instance_fields(fn_idx, cid, &fields)?;
                    self.fns[fn_idx].emit_reg_op(op::LDA, ret_r);
                    self.fns[fn_idx].free_to(ret_r);
                }
                self.fns[fn_idx].free_to(nt_reg);
            }
            ExprKind::SuperMember { property } => {
                self.emit_load_super_target(fn_idx)?;
                let atom = self.atoms.intern_str(property)?;
                self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
            }
            ExprKind::SuperIndex { index } => {
                let obj_reg = self.fns[fn_idx].alloc_reg()?;
                self.emit_load_super_target(fn_idx)?;
                self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                self.emit_expr(fn_idx, index)?;
                self.fns[fn_idx].emit_reg_op(op::GET_ELEM, obj_reg);
                self.fns[fn_idx].free_to(obj_reg);
            }
            ExprKind::Number(n) => self.fns[fn_idx].emit_number(*n, &mut self.consts)?,
            ExprKind::BigInt(raw) => {
                let atom = self.atoms.intern_str(raw)?;
                let k = self.consts.intern(Constant::BigInt(atom))?;
                self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
            }
            ExprKind::String(s) => {
                let atom = self.atoms.intern_utf16(&s.0)?;
                let k = self.consts.intern(Constant::String(atom))?;
                self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
            }
            ExprKind::RegExp { pattern, flags } => {
                let pat_atom = self.atoms.intern_utf16(&pattern.0)?;
                let flags_atom = self.atoms.intern_str(flags)?;
                self.fns[fn_idx].emit_atom_atom(op::NEW_REGEXP, pat_atom, flags_atom);
            }
            ExprKind::Yield { value, delegate } => {
                if *delegate {
                    let is_async_gen = (self.fns[fn_idx].flags
                        & (fn_flags::ASYNC | fn_flags::GENERATOR))
                        == (fn_flags::ASYNC | fn_flags::GENERATOR);
                    if is_async_gen {
                        let base = self.fns[fn_idx].alloc_contiguous(8)?;
                        let src_reg = base;
                        let sym_reg = base + 1;
                        let iter_reg = base + 2;
                        let method_reg = base + 3;
                        let sent_reg = base + 4;
                        let mode_reg = base + 5;
                        let res_reg = base + 6;
                        let val_reg = base + 7;
                        if let Some(e) = value {
                            self.emit_expr(fn_idx, e)?;
                        } else {
                            self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        }
                        self.fns[fn_idx].emit_reg_op(op::STA, src_reg);
                        let a_sym = self.atoms.intern_str("Symbol")?;
                        let a_aiter = self.atoms.intern_str("asyncIterator")?;
                        let a_next = self.atoms.intern_str("next")?;
                        let a_done = self.atoms.intern_str("done")?;
                        let a_value = self.atoms.intern_str("value")?;
                        self.fns[fn_idx].emit_u16_idx_op(op::LOAD_GLOBAL, a_sym);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_aiter);
                        self.fns[fn_idx].emit_reg_op(op::STA, sym_reg);
                        self.fns[fn_idx].emit_reg_op(op::GET_ELEM, src_reg);
                        self.fns[fn_idx].emit_reg_op(op::STA, method_reg);
                        self.fns[fn_idx].emit_op(op::LD_NULL);
                        self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
                        self.fns[fn_idx].emit_reg_op(op::LDA, method_reg);
                        self.fns[fn_idx].emit_reg_op(op::EQ, val_reg);
                        let jmp_sync = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
                        self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, method_reg, src_reg, 0);
                        self.fns[fn_idx].emit_reg_op(op::STA, iter_reg);
                        self.fns[fn_idx].emit_op(op::LD_TRUE);
                        self.fns[fn_idx].emit_reg_op(op::STA, mode_reg);
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        self.fns[fn_idx].emit_reg_op(op::STA, sent_reg);
                        let jmp_loop = self.fns[fn_idx].emit_jump(op::JMP);
                        let sync_lbl = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(jmp_sync, sync_lbl);
                        self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
                        self.fns[fn_idx].emit_reg_op(op::FOR_OF_INIT, iter_reg);
                        self.fns[fn_idx].emit_op(op::LD_FALSE);
                        self.fns[fn_idx].emit_reg_op(op::STA, mode_reg);
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        self.fns[fn_idx].emit_reg_op(op::STA, sent_reg);
                        let loop_start = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(jmp_loop, loop_start);
                        self.fns[fn_idx].emit_reg_op(op::LDA, mode_reg);
                        let jmp_sync_step = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
                        self.fns[fn_idx].emit_reg_op(op::LDA, iter_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_next);
                        self.fns[fn_idx].emit_reg_op(op::STA, method_reg);
                        self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, method_reg, iter_reg, 1);
                        self.fns[fn_idx].emit_op(op::AWAIT);
                        self.fns[fn_idx].emit_reg_op(op::STA, res_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_done);
                        let async_done_jmp = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
                        self.fns[fn_idx].emit_reg_op(op::LDA, res_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_value);
                        self.fns[fn_idx].emit_op(op::AWAIT);
                        self.fns[fn_idx].emit_op(op::YIELD);
                        self.fns[fn_idx].emit_reg_op(op::STA, sent_reg);
                        self.fns[fn_idx].emit_jump_to(op::JMP, loop_start);
                        let sync_step = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(jmp_sync_step, sync_step);
                        self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                        let sync_done_jmp = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
                        self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                        self.fns[fn_idx].emit_op(op::AWAIT);
                        self.fns[fn_idx].emit_op(op::YIELD);
                        self.fns[fn_idx].emit_reg_op(op::STA, sent_reg);
                        self.fns[fn_idx].emit_jump_to(op::JMP, loop_start);
                        let async_done = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(async_done_jmp, async_done);
                        self.fns[fn_idx].emit_reg_op(op::LDA, res_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_value);
                        let end_jmp = self.fns[fn_idx].emit_jump(op::JMP);
                        let sync_done = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(sync_done_jmp, sync_done);
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        let end = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(end_jmp, end);
                        self.fns[fn_idx].free_to(base);
                    } else {
                        if let Some(e) = value {
                            self.emit_expr(fn_idx, e)?;
                        } else {
                            self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        }
                        let iter_r = self.fns[fn_idx].alloc_reg()?;
                        let val_r = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_reg_op(op::FOR_OF_INIT, iter_r);
                        let loop_start = self.fns[fn_idx].pc();
                        self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_r, val_r);
                        let exit_jmp = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
                        self.fns[fn_idx].emit_reg_op(op::LDA, val_r);
                        self.fns[fn_idx].emit_op(op::YIELD);
                        let back = self.fns[fn_idx].emit_jump(op::JMP);
                        self.fns[fn_idx].patch_jump(back, loop_start);
                        let end = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(exit_jmp, end);
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        self.fns[fn_idx].free_to(iter_r);
                    }
                } else {
                    if let Some(e) = value {
                        self.emit_expr(fn_idx, e)?;
                    } else {
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                    }
                    self.fns[fn_idx].emit_op(op::YIELD);
                }
            }
            ExprKind::Await(e) => {
                self.emit_expr(fn_idx, e)?;
                self.fns[fn_idx].emit_op(op::AWAIT);
            }
            ExprKind::Ident(name) => self.emit_load_binding(fn_idx, name)?,
            ExprKind::Array(elems) => {
                let arr_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                self.fns[fn_idx].emit_reg_op(op::STA, arr_reg);
                for el in elems {
                    match el {
                        ArrayElem::Hole => {
                            self.fns[fn_idx].emit_op(op::LD_HOLE);
                            self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, arr_reg);
                        }
                        ArrayElem::Expr(e) => {
                            self.emit_expr(fn_idx, e)?;
                            self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, arr_reg);
                        }
                        ArrayElem::Spread(e) => {
                            self.emit_expr(fn_idx, e)?;
                            self.fns[fn_idx].emit_reg_op(op::ARRAY_SPREAD, arr_reg);
                        }
                    }
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, arr_reg);
                self.fns[fn_idx].free_to(arr_reg);
            }
            ExprKind::Object(props) => {
                let obj_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_op(op::NEW_OBJ);
                self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                let mut seen_proto_setter = false;
                for p in props {
                    if p.is_spread {
                        self.emit_expr(fn_idx, &p.value)?;
                        self.fns[fn_idx].emit_reg_op(op::OBJ_SPREAD, obj_reg);
                        continue;
                    }
                    if !p.is_method
                        && !p.is_shorthand
                        && p.accessor_kind == 0
                        && is_proto_key(&p.key)
                    {
                        if seen_proto_setter {
                            return Err(CompileError::syntax(
                                p.span,
                                "propiedad '__proto__' duplicada en literal de objeto",
                            ));
                        }
                        seen_proto_setter = true;
                        self.emit_expr(fn_idx, &p.value)?;
                        self.fns[fn_idx].emit_reg_op(op::SET_PROTO, obj_reg);
                        continue;
                    }
                    match &p.key {
                        PropKey::Ident(n) => {
                            let fn_name = match p.accessor_kind {
                                1 => format!("get {n}"),
                                2 => format!("set {n}"),
                                _ => n.clone(),
                            };
                            self.emit_expr_named(fn_idx, &p.value, Some(fn_name.as_str()))?;
                            let atom = self.atoms.intern_str(n)?;
                            if p.accessor_kind != 0 {
                                self.fns[fn_idx].emit_def_method(obj_reg, atom, p.accessor_kind);
                            } else {
                                self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                            }
                        }
                        PropKey::String(s) => {
                            let base_name = String::from_utf16_lossy(&s.0);
                            let fn_name = match p.accessor_kind {
                                1 => format!("get {base_name}"),
                                2 => format!("set {base_name}"),
                                _ => base_name,
                            };
                            self.emit_expr_named(fn_idx, &p.value, Some(fn_name.as_str()))?;
                            let atom = self.atoms.intern_utf16(&s.0)?;
                            if p.accessor_kind != 0 {
                                self.fns[fn_idx].emit_def_method(obj_reg, atom, p.accessor_kind);
                            } else {
                                self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                            }
                        }
                        PropKey::Number(n) => {
                            if p.accessor_kind != 0 {
                                let ns = if *n == 0.0 {
                                    String::from("0")
                                } else {
                                    format!("{n}")
                                };
                                let fn_name = if p.accessor_kind == 1 {
                                    format!("get {ns}")
                                } else {
                                    format!("set {ns}")
                                };
                                self.emit_expr_named(fn_idx, &p.value, Some(fn_name.as_str()))?;
                                let atom = self.atoms.intern_str(&ns)?;
                                self.fns[fn_idx].emit_def_method(obj_reg, atom, p.accessor_kind);
                            } else {
                                let k_reg = self.fns[fn_idx].alloc_reg()?;
                                self.fns[fn_idx].emit_number(*n, &mut self.consts)?;
                                self.fns[fn_idx].emit_reg_op(op::STA, k_reg);
                                self.emit_expr(fn_idx, &p.value)?;
                                self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, obj_reg, k_reg);
                                self.fns[fn_idx].free_to(k_reg);
                            }
                        }
                        PropKey::Computed(ke) => {
                            if p.accessor_kind != 0 {
                                let v_reg = self.fns[fn_idx].alloc_reg()?;
                                self.emit_expr(fn_idx, &p.value)?;
                                self.fns[fn_idx].emit_reg_op(op::STA, v_reg);
                                self.emit_define_computed_accessor(
                                    fn_idx,
                                    obj_reg,
                                    ke,
                                    v_reg,
                                    p.accessor_kind,
                                    true,
                                )?;
                                self.fns[fn_idx].free_to(v_reg);
                            } else {
                                let k_reg = self.fns[fn_idx].alloc_reg()?;
                                self.emit_expr(fn_idx, ke)?;
                                self.fns[fn_idx].emit_reg_op(op::STA, k_reg);
                                self.emit_expr(fn_idx, &p.value)?;
                                self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, obj_reg, k_reg);
                                self.fns[fn_idx].free_to(k_reg);
                            }
                        }
                    }
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                self.fns[fn_idx].free_to(obj_reg);
            }
            ExprKind::Function(f) => {
                if let Some(name) = &f.name {
                    self.fns[fn_idx].push_scope();
                    let self_cell = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_op(op::LD_UNDEF);
                    self.fns[fn_idx].emit_reg_op(op::MAKE_CELL, self_cell);
                    if let Some(scope) = self.fns[fn_idx].scopes.last_mut() {
                        scope
                            .bindings
                            .insert(name.clone(), Binding::Cell(self_cell));
                        scope.consts.insert(name.clone());
                    }
                    let child = self.compile_function(fn_idx, f, 0)?;
                    self.fns[fn_idx].pop_scope();
                    self.emit_make_closure(fn_idx, child)?;
                    self.fns[fn_idx].emit_reg_op(op::STORE_CELL, self_cell);
                    self.fns[fn_idx].free_to(self_cell);
                } else {
                    let child = self.compile_function(fn_idx, f, 0)?;
                    self.emit_make_closure(fn_idx, child)?;
                }
            }
            ExprKind::Class(c) => {
                let r = self.emit_class(fn_idx, c, None)?;
                self.fns[fn_idx].emit_reg_op(op::LDA, r);
                self.fns[fn_idx].free_to(r);
            }
            ExprKind::Template { quasis, exprs } => {
                let acc_reg = self.fns[fn_idx].alloc_reg()?;
                let first_atom = self.atoms.intern_utf16(&quasis[0].0)?;
                let k = self.consts.intern(Constant::String(first_atom))?;
                self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
                self.fns[fn_idx].emit_reg_op(op::STA, acc_reg);
                for (i, e) in exprs.iter().enumerate() {
                    self.emit_expr(fn_idx, e)?;
                    self.fns[fn_idx].emit_reg_op(op::ADD, acc_reg);
                    self.fns[fn_idx].emit_reg_op(op::STA, acc_reg);
                    if let Some(q) = quasis.get(i + 1)
                        && !q.0.is_empty()
                    {
                        let a = self.atoms.intern_utf16(&q.0)?;
                        let kk = self.consts.intern(Constant::String(a))?;
                        self.fns[fn_idx].emit_u16_idx_op(op::LDK, kk);
                        self.fns[fn_idx].emit_reg_op(op::ADD, acc_reg);
                        self.fns[fn_idx].emit_reg_op(op::STA, acc_reg);
                    }
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, acc_reg);
                self.fns[fn_idx].free_to(acc_reg);
            }
            ExprKind::TaggedTemplate {
                tag,
                quasis,
                raw_quasis,
                exprs,
            } => {
                let (callee_reg, recv_opt) = match &tag.kind {
                    ExprKind::Member { object, property } => {
                        let recv_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                        let callee_reg = self.fns[fn_idx].alloc_reg()?;
                        let atom = self.atoms.intern_str(property)?;
                        self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                        self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                        (callee_reg, Some(recv_reg))
                    }
                    ExprKind::PrivateMember { object, name } => {
                        let recv_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                        let callee_reg = self.fns[fn_idx].alloc_reg()?;
                        let atom = self.resolve_private_atom(tag.span, name)?;
                        self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                        self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                        (callee_reg, Some(recv_reg))
                    }
                    ExprKind::Index { object, index } => {
                        let recv_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                        let callee_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, index)?;
                        self.fns[fn_idx].emit_reg_op(op::GET_ELEM, recv_reg);
                        self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                        (callee_reg, Some(recv_reg))
                    }
                    _ => {
                        let callee_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, tag)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                        (callee_reg, None)
                    }
                };
                let strings_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                self.fns[fn_idx].emit_reg_op(op::STA, strings_reg);
                for q in quasis {
                    let a = self.atoms.intern_utf16(&q.0)?;
                    let k = self.consts.intern(Constant::String(a))?;
                    self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
                    self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, strings_reg);
                }
                let raw_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                self.fns[fn_idx].emit_reg_op(op::STA, raw_reg);
                for rq in raw_quasis {
                    let a = self.atoms.intern_utf16(&rq.0)?;
                    let k = self.consts.intern(Constant::String(a))?;
                    self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
                    self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, raw_reg);
                }
                let raw_atom = self.atoms.intern_str("raw")?;
                self.fns[fn_idx].emit_reg_op(op::LDA, raw_reg);
                self.fns[fn_idx].emit_reg_atom(op::SET_PROP, strings_reg, raw_atom);
                self.fns[fn_idx].free_to(raw_reg);

                let argc = u16::try_from(1 + exprs.len())
                    .map_err(|_| CompileError::resource(expr.span, "demasiados argumentos"))?;
                let call_callee = self.fns[fn_idx].alloc_reg()?;
                let base_r = self.fns[fn_idx].alloc_contiguous(argc)?;
                self.fns[fn_idx].emit_reg_op(op::LDA, callee_reg);
                self.fns[fn_idx].emit_reg_op(op::STA, call_callee);
                self.fns[fn_idx].emit_reg_op(op::LDA, strings_reg);
                self.fns[fn_idx].emit_reg_op(op::STA, base_r);
                for (i, e) in exprs.iter().enumerate() {
                    self.emit_expr(fn_idx, e)?;
                    self.fns[fn_idx].emit_reg_op(op::STA, base_r + 1 + i as u16);
                }
                if let Some(recv_reg) = recv_opt {
                    self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, call_callee, recv_reg, argc);
                    self.fns[fn_idx].free_to(recv_reg);
                } else {
                    self.fns[fn_idx].emit_reg_op(op::LDA, call_callee);
                    self.fns[fn_idx].emit_reg_cnt(op::CALL, base_r, argc);
                    self.fns[fn_idx].free_to(callee_reg);
                }
            }
            ExprKind::OptionalChain { base, ops } => {
                let cur_reg = self.fns[fn_idx].alloc_reg()?;
                let recv_reg = self.fns[fn_idx].alloc_reg()?;
                let mut short_jmps = Vec::new();
                self.emit_expr(fn_idx, base)?;
                self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                self.fns[fn_idx].emit_op(op::LD_UNDEF);
                self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                for step in ops {
                    let is_opt = match step {
                        OptionalOp::Member { optional, .. }
                        | OptionalOp::PrivateMember { optional, .. }
                        | OptionalOp::Index { optional, .. }
                        | OptionalOp::Call { optional, .. } => *optional,
                    };
                    if is_opt {
                        self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                        let ok = self.fns[fn_idx].emit_jump(op::JMP_NULLISH);
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        short_jmps.push(self.fns[fn_idx].emit_jump(op::JMP));
                        let cont = self.fns[fn_idx].pc();
                        self.fns[fn_idx].patch_jump(ok, cont);
                    }
                    match step {
                        OptionalOp::Member { property, .. } => {
                            self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                            self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                            let atom = self.atoms.intern_str(property)?;
                            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                            self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                        }
                        OptionalOp::PrivateMember { name, .. } => {
                            let atom = self.resolve_private_atom(expr.span, name)?;
                            self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                            self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                            self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                        }
                        OptionalOp::Index { index, .. } => {
                            self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                            self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                            self.emit_expr(fn_idx, index)?;
                            self.fns[fn_idx].emit_reg_op(op::GET_ELEM, recv_reg);
                            self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                        }
                        OptionalOp::Call { args, .. } => {
                            if args.iter().any(|a| a.is_spread) {
                                let arr_reg = self.emit_args_array(fn_idx, args)?;
                                self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                                self.fns[fn_idx].emit_reg_reg(op::CALL_SPREAD, cur_reg, arr_reg);
                                self.fns[fn_idx].free_to(arr_reg);
                            } else {
                                let argc = u16::try_from(args.len()).map_err(|_| {
                                    CompileError::resource(expr.span, "demasiados argumentos")
                                })?;
                                let call_callee = self.fns[fn_idx].alloc_reg()?;
                                let base_r = self.fns[fn_idx].alloc_contiguous(argc)?;
                                self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                self.fns[fn_idx].emit_reg_op(op::STA, call_callee);
                                for (i, a) in args.iter().enumerate() {
                                    self.emit_expr(fn_idx, &a.expr)?;
                                    self.fns[fn_idx].emit_reg_op(op::STA, base_r + i as u16);
                                }
                                self.fns[fn_idx].emit_reg_reg_cnt(
                                    op::CALL_METHOD,
                                    call_callee,
                                    recv_reg,
                                    argc,
                                );
                                self.fns[fn_idx].free_to(call_callee);
                            }
                            self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                            self.fns[fn_idx].emit_op(op::LD_UNDEF);
                            self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                        }
                    }
                }
                self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                let end = self.fns[fn_idx].pc();
                for j in short_jmps {
                    self.fns[fn_idx].patch_jump(j, end);
                }
                self.fns[fn_idx].free_to(cur_reg);
            }
            ExprKind::Member { .. }
            | ExprKind::PrivateMember { .. }
            | ExprKind::Index { .. }
            | ExprKind::Call { .. } => self.emit_chain_expr(fn_idx, expr)?,
            ExprKind::PrivateIn { name, object } => {
                let atom = self.resolve_private_atom(expr.span, name)?;
                let key_reg = self.fns[fn_idx].alloc_reg()?;
                let k = self.consts.intern(Constant::String(atom))?;
                self.fns[fn_idx].emit_u16_idx_op(op::LDK, k);
                self.fns[fn_idx].emit_reg_op(op::STA, key_reg);
                self.emit_expr(fn_idx, object)?;
                self.fns[fn_idx].emit_reg_op(op::IN, key_reg);
                self.fns[fn_idx].free_to(key_reg);
            }
            ExprKind::New { callee, args } => {
                let callee_reg = self.fns[fn_idx].alloc_reg()?;
                self.emit_expr(fn_idx, callee)?;
                self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                if args.iter().any(|a| a.is_spread) {
                    let arr_reg = self.emit_args_array(fn_idx, args)?;
                    self.fns[fn_idx].emit_reg_reg(op::CONSTRUCT_SPREAD, callee_reg, arr_reg);
                } else {
                    let argc = u16::try_from(args.len())
                        .map_err(|_| CompileError::resource(expr.span, "demasiados argumentos"))?;
                    let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                    for (i, a) in args.iter().enumerate() {
                        self.emit_expr(fn_idx, &a.expr)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                    }
                    self.fns[fn_idx].emit_reg_op(op::LDA, callee_reg);
                    let call_base = if argc == 0 { callee_reg } else { base };
                    self.fns[fn_idx].emit_reg_cnt(op::CONSTRUCT, call_base, argc);
                }
                self.fns[fn_idx].free_to(callee_reg);
            }
            ExprKind::Unary { op: uop, arg } => match uop {
                UnaryOp::Typeof => {
                    if let ExprKind::Ident(name) = &arg.kind
                        && self.fns[fn_idx].lookup_local(name).is_none()
                        && !self.fns[fn_idx].upvalue_map.contains_key(name)
                        && !self.fns[fn_idx]
                            .parent_idx
                            .is_some_and(|p| self.has_ancestor_local(p, name))
                    {
                        let atom = self.atoms.intern_str(name)?;
                        self.fns[fn_idx].emit_u16_idx_op(op::TYPEOF_GLOBAL, atom);
                    } else {
                        self.emit_expr(fn_idx, arg)?;
                        self.fns[fn_idx].emit_op(op::TYPEOF);
                    }
                }
                UnaryOp::Void => {
                    self.emit_expr(fn_idx, arg)?;
                    self.fns[fn_idx].emit_op(op::LD_UNDEF);
                }
                UnaryOp::Delete => match &arg.kind {
                    ExprKind::Ident(_) if self.fns[fn_idx].is_strict => {
                        return Err(CompileError::syntax(
                            arg.span,
                            "delete de identificador no permitido en modo estricto",
                        ));
                    }
                    ExprKind::Ident(_) => {
                        self.fns[fn_idx].emit_op(op::LD_TRUE);
                    }
                    ExprKind::Member { object, property } => {
                        self.emit_expr(fn_idx, object)?;
                        let atom = self.atoms.intern_str(property)?;
                        self.fns[fn_idx].emit_u16_idx_op(op::DEL_PROP, atom);
                    }
                    ExprKind::Index { object, index } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        self.emit_expr(fn_idx, index)?;
                        self.fns[fn_idx].emit_reg_op(op::DEL_ELEM, obj_reg);
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    ExprKind::OptionalChain { base, ops } => {
                        let cur_reg = self.fns[fn_idx].alloc_reg()?;
                        let recv_reg = self.fns[fn_idx].alloc_reg()?;
                        let mut short_jmps = Vec::new();
                        self.emit_expr(fn_idx, base)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                        if let Some((last, prefix)) = ops.split_last() {
                            for step in prefix {
                                let is_opt = match step {
                                    OptionalOp::Member { optional, .. }
                                    | OptionalOp::PrivateMember { optional, .. }
                                    | OptionalOp::Index { optional, .. }
                                    | OptionalOp::Call { optional, .. } => *optional,
                                };
                                if is_opt {
                                    self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                    let ok = self.fns[fn_idx].emit_jump(op::JMP_NULLISH);
                                    self.fns[fn_idx].emit_op(op::LD_TRUE);
                                    short_jmps.push(self.fns[fn_idx].emit_jump(op::JMP));
                                    let cont = self.fns[fn_idx].pc();
                                    self.fns[fn_idx].patch_jump(ok, cont);
                                }
                                match step {
                                    OptionalOp::Member { property, .. } => {
                                        self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                                        let atom = self.atoms.intern_str(property)?;
                                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                                        self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                                    }
                                    OptionalOp::PrivateMember { name, .. } => {
                                        let atom = self.resolve_private_atom(arg.span, name)?;
                                        self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                                        self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                                    }
                                    OptionalOp::Index { index, .. } => {
                                        self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                                        self.emit_expr(fn_idx, index)?;
                                        self.fns[fn_idx].emit_reg_op(op::GET_ELEM, recv_reg);
                                        self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                                    }
                                    OptionalOp::Call { args, .. } => {
                                        let argc = u16::try_from(args.len()).map_err(|_| {
                                            CompileError::resource(
                                                arg.span,
                                                "demasiados argumentos",
                                            )
                                        })?;
                                        let call_callee = self.fns[fn_idx].alloc_reg()?;
                                        let base_r = self.fns[fn_idx].alloc_contiguous(argc)?;
                                        self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                        self.fns[fn_idx].emit_reg_op(op::STA, call_callee);
                                        for (i, a) in args.iter().enumerate() {
                                            self.emit_expr(fn_idx, &a.expr)?;
                                            self.fns[fn_idx]
                                                .emit_reg_op(op::STA, base_r + i as u16);
                                        }
                                        self.fns[fn_idx].emit_reg_reg_cnt(
                                            op::CALL_METHOD,
                                            call_callee,
                                            recv_reg,
                                            argc,
                                        );
                                        self.fns[fn_idx].free_to(call_callee);
                                        self.fns[fn_idx].emit_reg_op(op::STA, cur_reg);
                                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                                        self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                                    }
                                }
                            }
                            let last_opt = match last {
                                OptionalOp::Member { optional, .. }
                                | OptionalOp::PrivateMember { optional, .. }
                                | OptionalOp::Index { optional, .. }
                                | OptionalOp::Call { optional, .. } => *optional,
                            };
                            if last_opt {
                                self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                let ok = self.fns[fn_idx].emit_jump(op::JMP_NULLISH);
                                self.fns[fn_idx].emit_op(op::LD_TRUE);
                                short_jmps.push(self.fns[fn_idx].emit_jump(op::JMP));
                                let cont = self.fns[fn_idx].pc();
                                self.fns[fn_idx].patch_jump(ok, cont);
                            }
                            match last {
                                OptionalOp::Member { property, .. } => {
                                    self.fns[fn_idx].emit_reg_op(op::LDA, cur_reg);
                                    let atom = self.atoms.intern_str(property)?;
                                    self.fns[fn_idx].emit_u16_idx_op(op::DEL_PROP, atom);
                                }
                                OptionalOp::Index { index, .. } => {
                                    self.emit_expr(fn_idx, index)?;
                                    self.fns[fn_idx].emit_reg_op(op::DEL_ELEM, cur_reg);
                                }
                                _ => self.fns[fn_idx].emit_op(op::LD_TRUE),
                            }
                        } else {
                            self.fns[fn_idx].emit_op(op::LD_TRUE);
                        }
                        let end = self.fns[fn_idx].pc();
                        for j in short_jmps {
                            self.fns[fn_idx].patch_jump(j, end);
                        }
                        self.fns[fn_idx].free_to(cur_reg);
                    }
                    _ => {
                        self.emit_expr(fn_idx, arg)?;
                        self.fns[fn_idx].emit_op(op::LD_TRUE);
                    }
                },
                UnaryOp::Neg => {
                    if let ExprKind::Number(n) = arg.kind {
                        self.fns[fn_idx].emit_number(-n, &mut self.consts)?;
                    } else {
                        self.emit_expr(fn_idx, arg)?;
                        self.fns[fn_idx].emit_op(op::NEG);
                    }
                }
                UnaryOp::Pos => {
                    self.emit_expr(fn_idx, arg)?;
                    self.fns[fn_idx].emit_op(op::POS);
                }
                UnaryOp::Not => {
                    self.emit_expr(fn_idx, arg)?;
                    self.fns[fn_idx].emit_op(op::LOG_NOT);
                }
                UnaryOp::BitNot => {
                    self.emit_expr(fn_idx, arg)?;
                    self.fns[fn_idx].emit_op(op::BIT_NOT);
                }
            },
            ExprKind::Update {
                op: up,
                prefix,
                arg,
            } => {
                let old_reg = self.fns[fn_idx].alloc_reg()?;
                let uop = if *up == UpdateOp::Inc {
                    op::INC
                } else {
                    op::DEC
                };
                match &arg.kind {
                    ExprKind::Ident(name) => {
                        self.check_strict_ident(
                            fn_idx,
                            arg.span,
                            name,
                            "no se puede modificar 'eval' o 'arguments' en modo estricto",
                        )?;
                        self.emit_load_binding(fn_idx, name)?;
                        self.fns[fn_idx].emit_reg_op(uop, old_reg);
                        self.emit_store_binding(fn_idx, name)?;
                        if !prefix {
                            self.fns[fn_idx].emit_reg_op(op::LDA, old_reg);
                        }
                    }
                    ExprKind::Member { object, property } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        let atom = self.atoms.intern_str(property)?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                        self.fns[fn_idx].emit_reg_op(uop, old_reg);
                        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                        if !prefix {
                            self.fns[fn_idx].emit_reg_op(op::LDA, old_reg);
                        }
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    ExprKind::PrivateMember { object, name } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        let atom = self.resolve_private_atom(arg.span, name)?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                        self.fns[fn_idx].emit_reg_op(uop, old_reg);
                        self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                        if !prefix {
                            self.fns[fn_idx].emit_reg_op(op::LDA, old_reg);
                        }
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    ExprKind::Index { object, index } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        let idx_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        self.emit_expr(fn_idx, index)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, idx_reg);
                        self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                        self.fns[fn_idx].emit_op(op::CHECK_OBJ_COERCIBLE);
                        self.fns[fn_idx].emit_reg_op(op::LDA, idx_reg);
                        self.fns[fn_idx].emit_op(op::TO_PROP_KEY);
                        self.fns[fn_idx].emit_reg_op(op::STA, idx_reg);
                        self.fns[fn_idx].emit_reg_op(op::GET_ELEM, obj_reg);
                        self.fns[fn_idx].emit_reg_op(uop, old_reg);
                        self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, obj_reg, idx_reg);
                        if !prefix {
                            self.fns[fn_idx].emit_reg_op(op::LDA, old_reg);
                        }
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    _ => return Err(CompileError::syntax(arg.span, "LHS inválido en ++/--")),
                }
                self.fns[fn_idx].free_to(old_reg);
            }
            ExprKind::Binary { .. } => {
                let mut cur = expr;
                let mut chain: Vec<(BinaryOp, &Expr)> = Vec::new();
                while let ExprKind::Binary { op, left, right } = &cur.kind {
                    chain.push((*op, right));
                    cur = left;
                }
                let mut direct = chain.last().and_then(|(bop, right)| {
                    if matches!(
                        bop,
                        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Rem
                    ) && matches!(right.kind, ExprKind::Number(_))
                    {
                        None
                    } else {
                        self.stable_lhs(fn_idx, cur, right)
                    }
                });
                if direct.is_none() {
                    self.emit_expr(fn_idx, cur)?;
                }
                let lhs_reg = self.fns[fn_idx].alloc_reg()?;
                for (bop, right) in chain.into_iter().rev() {
                    let literal = match &right.kind {
                        ExprKind::Number(n) => Some(*n),
                        ExprKind::Unary {
                            op: UnaryOp::Neg,
                            arg,
                        } => {
                            if let ExprKind::Number(n) = arg.kind {
                                Some(-n)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(n) = literal
                        && n.to_bits() == (n as i8 as f64).to_bits()
                        && let Some(code) = match bop {
                            BinaryOp::Add => Some(op::ADD_I8),
                            BinaryOp::Sub => Some(op::SUB_I8),
                            BinaryOp::Mul => Some(op::MUL_I8),
                            BinaryOp::Rem => Some(op::REM_I8),
                            _ => None,
                        }
                    {
                        self.fns[fn_idx].emit_op(code);
                        self.fns[fn_idx].emit_u8(n as i8 as u8);
                        continue;
                    }
                    let lhs_reg = direct.take().unwrap_or_else(|| {
                        self.fns[fn_idx].emit_reg_op(op::STA, lhs_reg);
                        lhs_reg
                    });
                    self.emit_expr(fn_idx, right)?;
                    let code = match bop {
                        BinaryOp::Add => op::ADD,
                        BinaryOp::Sub => op::SUB,
                        BinaryOp::Mul => op::MUL,
                        BinaryOp::Div => op::DIV,
                        BinaryOp::Rem => op::REM,
                        BinaryOp::Pow => op::POW,
                        BinaryOp::BitAnd => op::BIT_AND,
                        BinaryOp::BitOr => op::BIT_OR,
                        BinaryOp::BitXor => op::BIT_XOR,
                        BinaryOp::Shl => op::SHL,
                        BinaryOp::Shr => op::SHR,
                        BinaryOp::Ushr => op::USHR,
                        BinaryOp::Eq => op::EQ,
                        BinaryOp::Ne => op::NE,
                        BinaryOp::StrictEq => op::STRICT_EQ,
                        BinaryOp::StrictNe => op::STRICT_NE,
                        BinaryOp::Lt => op::LT,
                        BinaryOp::Le => op::LE,
                        BinaryOp::Gt => op::GT,
                        BinaryOp::Ge => op::GE,
                        BinaryOp::In => op::IN,
                        BinaryOp::InstanceOf => op::INSTANCEOF,
                    };
                    self.fns[fn_idx].emit_reg_op(code, lhs_reg);
                }
                self.fns[fn_idx].free_to(lhs_reg);
            }
            ExprKind::Logical { .. } => {
                let mut cur = expr;
                let mut chain: Vec<(LogicalOp, &Expr)> = Vec::new();
                while let ExprKind::Logical { op, left, right } = &cur.kind {
                    chain.push((*op, right));
                    cur = left;
                }
                self.emit_expr(fn_idx, cur)?;
                for (lop, right) in chain.into_iter().rev() {
                    let short = match lop {
                        LogicalOp::And => self.fns[fn_idx].emit_jump(op::JMP_FALSE),
                        LogicalOp::Or => self.fns[fn_idx].emit_jump(op::JMP_TRUE),
                        LogicalOp::Nullish => self.fns[fn_idx].emit_jump(op::JMP_NULLISH),
                    };
                    self.emit_expr(fn_idx, right)?;
                    let end = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(short, end);
                }
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                if self.optimize
                    && let Some(cv) = try_eval_const_expr(cond, 0)
                {
                    if cv.to_bool() {
                        return self.emit_expr(fn_idx, then_expr);
                    }
                    return self.emit_expr(fn_idx, else_expr);
                }
                let jmp_else = self.emit_false_branch(fn_idx, cond)?;
                self.emit_expr(fn_idx, then_expr)?;
                let jmp_end = self.fns[fn_idx].emit_jump(op::JMP);
                let else_pc = self.fns[fn_idx].pc();
                self.fns[fn_idx].patch_jump(jmp_else, else_pc);
                self.emit_expr(fn_idx, else_expr)?;
                let end = self.fns[fn_idx].pc();
                self.fns[fn_idx].patch_jump(jmp_end, end);
            }
            ExprKind::Assign {
                op: aop,
                left,
                right,
            } => {
                let bop = match aop {
                    AssignOp::Assign => None,
                    AssignOp::Add => Some(op::ADD),
                    AssignOp::Sub => Some(op::SUB),
                    AssignOp::Mul => Some(op::MUL),
                    AssignOp::Div => Some(op::DIV),
                    AssignOp::Rem => Some(op::REM),
                    AssignOp::Pow => Some(op::POW),
                    AssignOp::BitAnd => Some(op::BIT_AND),
                    AssignOp::BitOr => Some(op::BIT_OR),
                    AssignOp::BitXor => Some(op::BIT_XOR),
                    AssignOp::Shl => Some(op::SHL),
                    AssignOp::Shr => Some(op::SHR),
                    AssignOp::Ushr => Some(op::USHR),
                    AssignOp::And | AssignOp::Or | AssignOp::Nullish => None,
                };
                let log_jmp = match aop {
                    AssignOp::And => Some(op::JMP_FALSE),
                    AssignOp::Or => Some(op::JMP_TRUE),
                    AssignOp::Nullish => Some(op::JMP_NULLISH),
                    _ => None,
                };
                match &left.kind {
                    ExprKind::Ident(name) => {
                        self.check_strict_ident(
                            fn_idx,
                            left.span,
                            name,
                            "no se puede asignar a 'eval' o 'arguments' en modo estricto",
                        )?;
                        if let Some(jmp_op) = log_jmp {
                            self.emit_load_binding(fn_idx, name)?;
                            let skip = self.fns[fn_idx].emit_jump(jmp_op);
                            self.emit_expr(fn_idx, right)?;
                            self.emit_store_binding(fn_idx, name)?;
                            let end = self.fns[fn_idx].pc();
                            self.fns[fn_idx].patch_jump(skip, end);
                        } else {
                            if let Some(code) = bop {
                                let lhs_reg = self.fns[fn_idx].alloc_reg()?;
                                self.emit_load_binding(fn_idx, name)?;
                                self.fns[fn_idx].emit_reg_op(op::STA, lhs_reg);
                                self.emit_expr(fn_idx, right)?;
                                self.fns[fn_idx].emit_reg_op(code, lhs_reg);
                                self.fns[fn_idx].free_to(lhs_reg);
                            } else {
                                self.emit_expr(fn_idx, right)?;
                            }
                            self.emit_store_binding(fn_idx, name)?;
                        }
                    }
                    ExprKind::Member { object, property } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        let atom = self.atoms.intern_str(property)?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        if let Some(jmp_op) = log_jmp {
                            self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                            let skip = self.fns[fn_idx].emit_jump(jmp_op);
                            self.emit_expr(fn_idx, right)?;
                            self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                            let end = self.fns[fn_idx].pc();
                            self.fns[fn_idx].patch_jump(skip, end);
                        } else {
                            if let Some(code) = bop {
                                let lhs_reg = self.fns[fn_idx].alloc_reg()?;
                                self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                                self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                                self.fns[fn_idx].emit_reg_op(op::STA, lhs_reg);
                                self.emit_expr(fn_idx, right)?;
                                self.fns[fn_idx].emit_reg_op(code, lhs_reg);
                                self.fns[fn_idx].free_to(lhs_reg);
                            } else {
                                self.emit_expr(fn_idx, right)?;
                            }
                            self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                        }
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    ExprKind::PrivateMember { object, name } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        let atom = self.resolve_private_atom(left.span, name)?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        if let Some(jmp_op) = log_jmp {
                            self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                            let skip = self.fns[fn_idx].emit_jump(jmp_op);
                            self.emit_expr(fn_idx, right)?;
                            self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                            let end = self.fns[fn_idx].pc();
                            self.fns[fn_idx].patch_jump(skip, end);
                        } else {
                            if let Some(code) = bop {
                                let lhs_reg = self.fns[fn_idx].alloc_reg()?;
                                self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                                self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                                self.fns[fn_idx].emit_reg_op(op::STA, lhs_reg);
                                self.emit_expr(fn_idx, right)?;
                                self.fns[fn_idx].emit_reg_op(code, lhs_reg);
                                self.fns[fn_idx].free_to(lhs_reg);
                            } else {
                                self.emit_expr(fn_idx, right)?;
                            }
                            self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                        }
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    ExprKind::Index { object, index } => {
                        let obj_reg = self.fns[fn_idx].alloc_reg()?;
                        let idx_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, object)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                        self.emit_expr(fn_idx, index)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, idx_reg);
                        if bop.is_some() || log_jmp.is_some() {
                            self.fns[fn_idx].emit_reg_op(op::LDA, obj_reg);
                            self.fns[fn_idx].emit_op(op::CHECK_OBJ_COERCIBLE);
                            self.fns[fn_idx].emit_reg_op(op::LDA, idx_reg);
                            self.fns[fn_idx].emit_op(op::TO_PROP_KEY);
                            self.fns[fn_idx].emit_reg_op(op::STA, idx_reg);
                        }
                        if let Some(jmp_op) = log_jmp {
                            self.fns[fn_idx].emit_reg_op(op::LDA, idx_reg);
                            self.fns[fn_idx].emit_reg_op(op::GET_ELEM, obj_reg);
                            let skip = self.fns[fn_idx].emit_jump(jmp_op);
                            self.emit_expr(fn_idx, right)?;
                            self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, obj_reg, idx_reg);
                            let end = self.fns[fn_idx].pc();
                            self.fns[fn_idx].patch_jump(skip, end);
                        } else {
                            if let Some(code) = bop {
                                let lhs_reg = self.fns[fn_idx].alloc_reg()?;
                                self.fns[fn_idx].emit_reg_op(op::LDA, idx_reg);
                                self.fns[fn_idx].emit_reg_op(op::GET_ELEM, obj_reg);
                                self.fns[fn_idx].emit_reg_op(op::STA, lhs_reg);
                                self.emit_expr(fn_idx, right)?;
                                self.fns[fn_idx].emit_reg_op(code, lhs_reg);
                                self.fns[fn_idx].free_to(lhs_reg);
                            } else {
                                self.emit_expr(fn_idx, right)?;
                            }
                            self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, obj_reg, idx_reg);
                        }
                        self.fns[fn_idx].free_to(obj_reg);
                    }
                    ExprKind::Array(_) | ExprKind::Object(_) if *aop == AssignOp::Assign => {
                        let rhs_reg = self.fns[fn_idx].alloc_reg()?;
                        self.emit_expr(fn_idx, right)?;
                        self.fns[fn_idx].emit_reg_op(op::STA, rhs_reg);
                        self.emit_destructure_assign(fn_idx, left, rhs_reg)?;
                        self.fns[fn_idx].emit_reg_op(op::LDA, rhs_reg);
                        self.fns[fn_idx].free_to(rhs_reg);
                    }
                    _ => {
                        return Err(CompileError::syntax(
                            left.span,
                            "destino de asignación inválido",
                        ));
                    }
                }
            }
            ExprKind::Sequence(exprs) => {
                for e in exprs {
                    self.emit_expr(fn_idx, e)?;
                }
            }
        }
        Ok(())
    }

    fn emit_destructure_assign(
        &mut self,
        fn_idx: usize,
        lhs: &Expr,
        rhs_reg: u16,
    ) -> Result<(), CompileError> {
        const MAX_CODEGEN_DEPTH: usize = 256;
        if self.pattern_depth >= MAX_CODEGEN_DEPTH {
            return Err(CompileError::recursion(lhs.span));
        }
        self.pattern_depth += 1;
        let res = self.emit_destructure_assign_inner(fn_idx, lhs, rhs_reg);
        self.pattern_depth -= 1;
        res
    }

    fn emit_destructure_assign_inner(
        &mut self,
        fn_idx: usize,
        lhs: &Expr,
        rhs_reg: u16,
    ) -> Result<(), CompileError> {
        match &lhs.kind {
            ExprKind::Array(elems) => {
                let iter_reg = self.fns[fn_idx].alloc_reg()?;
                self.fns[fn_idx].emit_reg_op(op::LDA, rhs_reg);
                self.fns[fn_idx].emit_reg_op(op::FOR_OF_INIT, iter_reg);
                let has_rest = elems.iter().any(|e| matches!(e, ArrayElem::Spread(_)));
                if !elems.is_empty() {
                    let try_start = self.fns[fn_idx].pc();
                    let val_reg = self.fns[fn_idx].alloc_reg()?;
                    for el in elems {
                        match el {
                            ArrayElem::Hole => {
                                self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                            }
                            ArrayElem::Spread(target) => {
                                let rest_arr = self.fns[fn_idx].alloc_reg()?;
                                self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                                self.fns[fn_idx].emit_reg_op(op::STA, rest_arr);
                                let head = self.fns[fn_idx].pc();
                                self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                                let done = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
                                self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                                self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, rest_arr);
                                self.fns[fn_idx].emit_jump_to(op::JMP, head);
                                let end = self.fns[fn_idx].pc();
                                self.fns[fn_idx].patch_jump(done, end);
                                self.emit_assign_target(fn_idx, target, rest_arr)?;
                                self.fns[fn_idx].free_to(rest_arr);
                            }
                            ArrayElem::Expr(elem) => {
                                self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
                                let got = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
                                self.fns[fn_idx].emit_op(op::LD_UNDEF);
                                self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
                                let got_lbl = self.fns[fn_idx].pc();
                                self.fns[fn_idx].patch_jump(got, got_lbl);
                                if let ExprKind::Assign {
                                    op: AssignOp::Assign,
                                    left,
                                    right: def,
                                } = &elem.kind
                                {
                                    let name = match &left.kind {
                                        ExprKind::Ident(n) => Some(n.as_str()),
                                        _ => None,
                                    };
                                    self.emit_default_if_undef(fn_idx, val_reg, def, name)?;
                                    self.emit_assign_target(fn_idx, left, val_reg)?;
                                } else {
                                    self.emit_assign_target(fn_idx, elem, val_reg)?;
                                }
                            }
                        }
                    }
                    self.fns[fn_idx].free_to(val_reg);
                    let try_end = self.fns[fn_idx].pc();
                    if !has_rest {
                        self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, iter_reg);
                    }
                    let jmp_after = self.fns[fn_idx].emit_jump(op::JMP);
                    let catch_pc = self.fns[fn_idx].pc();
                    let catch_reg = self.fns[fn_idx].alloc_reg()?;
                    let ignore_reg = self.fns[fn_idx].alloc_reg()?;
                    let close_start = self.fns[fn_idx].pc();
                    self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, iter_reg);
                    let close_end = self.fns[fn_idx].pc();
                    let rethrow_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].emit_reg_op(op::LDA, catch_reg);
                    self.fns[fn_idx].emit_op(op::THROW);
                    self.fns[fn_idx].push_exception(ExceptionHandler {
                        try_start,
                        try_end,
                        handler_pc: catch_pc,
                        catch_reg,
                        kind: HandlerKind::Catch,
                    });
                    self.fns[fn_idx].push_exception(ExceptionHandler {
                        try_start: close_start,
                        try_end: close_end,
                        handler_pc: rethrow_pc,
                        catch_reg: ignore_reg,
                        kind: HandlerKind::Catch,
                    });
                    self.fns[fn_idx].free_to(catch_reg);
                    let after_pc = self.fns[fn_idx].pc();
                    self.fns[fn_idx].patch_jump(jmp_after, after_pc);
                } else {
                    self.fns[fn_idx].emit_reg_op(op::FOR_OF_CLOSE, iter_reg);
                }
                self.fns[fn_idx].free_to(iter_reg);
            }
            ExprKind::Object(props) => {
                self.fns[fn_idx].emit_reg_op(op::LDA, rhs_reg);
                self.fns[fn_idx].emit_op(op::CHECK_OBJ_COERCIBLE);
                let has_rest = props.iter().any(|p| p.is_spread);
                let excl_reg = if has_rest {
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_op(op::NEW_ARRAY);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    Some(r)
                } else {
                    None
                };
                for p in props {
                    if p.is_spread {
                        let out_reg = self.fns[fn_idx].alloc_reg()?;
                        self.fns[fn_idx].emit_op(op::NEW_OBJ);
                        self.fns[fn_idx].emit_reg_op(op::STA, out_reg);
                        self.fns[fn_idx].emit_reg_op(op::LDA, rhs_reg);
                        self.fns[fn_idx].emit_reg_reg(
                            op::COPY_DATA_PROPS,
                            out_reg,
                            excl_reg.unwrap_or(out_reg),
                        );
                        self.emit_assign_target(fn_idx, &p.value, out_reg)?;
                        self.fns[fn_idx].free_to(out_reg);
                        continue;
                    }
                    let val_reg = self.emit_obj_prop_get_into(fn_idx, &p.key, rhs_reg, excl_reg)?;
                    if let ExprKind::Assign {
                        op: AssignOp::Assign,
                        left,
                        right: def,
                    } = &p.value.kind
                    {
                        let name = match &left.kind {
                            ExprKind::Ident(n) => Some(n.as_str()),
                            _ => None,
                        };
                        self.emit_default_if_undef(fn_idx, val_reg, def, name)?;
                        self.emit_assign_target(fn_idx, left, val_reg)?;
                    } else {
                        self.emit_assign_target(fn_idx, &p.value, val_reg)?;
                    }
                    self.fns[fn_idx].free_to(val_reg);
                }
                if let Some(excl) = excl_reg {
                    self.fns[fn_idx].free_to(excl);
                }
            }
            _ => return self.emit_assign_target(fn_idx, lhs, rhs_reg),
        }
        Ok(())
    }

    fn emit_assign_target(
        &mut self,
        fn_idx: usize,
        target: &Expr,
        val_reg: u16,
    ) -> Result<(), CompileError> {
        match &target.kind {
            ExprKind::Array(_) | ExprKind::Object(_) => {
                self.emit_destructure_assign(fn_idx, target, val_reg)
            }
            ExprKind::Ident(name) => {
                self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                self.emit_store_binding(fn_idx, name)
            }
            ExprKind::Member { object, property } => {
                let obj_reg = self.fns[fn_idx].alloc_reg()?;
                let atom = self.atoms.intern_str(property)?;
                self.emit_expr(fn_idx, object)?;
                self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                self.fns[fn_idx].free_to(obj_reg);
                Ok(())
            }
            ExprKind::PrivateMember { object, name } => {
                let obj_reg = self.fns[fn_idx].alloc_reg()?;
                let atom = self.resolve_private_atom(target.span, name)?;
                self.emit_expr(fn_idx, object)?;
                self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                self.fns[fn_idx].emit_reg_atom(op::SET_PROP, obj_reg, atom);
                self.fns[fn_idx].free_to(obj_reg);
                Ok(())
            }
            ExprKind::Index { object, index } => {
                let obj_reg = self.fns[fn_idx].alloc_reg()?;
                let idx_reg = self.fns[fn_idx].alloc_reg()?;
                self.emit_expr(fn_idx, object)?;
                self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                self.emit_expr(fn_idx, index)?;
                self.fns[fn_idx].emit_reg_op(op::STA, idx_reg);
                self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
                self.fns[fn_idx].emit_reg_reg(op::SET_ELEM, obj_reg, idx_reg);
                self.fns[fn_idx].free_to(obj_reg);
                Ok(())
            }
            _ => Err(CompileError::syntax(
                target.span,
                "destino de asignación inválido",
            )),
        }
    }

    fn emit_derived_ret_load(&mut self, fn_idx: usize) -> Result<(), CompileError> {
        if (self.fns[fn_idx].flags & fn_flags::DERIVED_CTOR) == 0 {
            return Ok(());
        }
        let Some(Binding::Cell(this_cell)) = self.fns[fn_idx]
            .scopes
            .first()
            .and_then(|s| s.bindings.get("\0this").copied())
        else {
            return Ok(());
        };
        let ret_r = self.fns[fn_idx].alloc_reg()?;
        let undef_r = self.fns[fn_idx].alloc_reg()?;
        self.fns[fn_idx].emit_reg_op(op::STA, ret_r);
        self.fns[fn_idx].emit_op(op::LD_UNDEF);
        self.fns[fn_idx].emit_reg_op(op::STA, undef_r);
        self.fns[fn_idx].emit_reg_op(op::LDA, ret_r);
        self.fns[fn_idx].emit_reg_op(op::STRICT_EQ, undef_r);
        let skip = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
        self.fns[fn_idx].emit_reg_op(op::LOAD_CELL, this_cell);
        let done = self.fns[fn_idx].emit_jump(op::JMP);
        let keep = self.fns[fn_idx].pc();
        self.fns[fn_idx].patch_jump(skip, keep);
        self.fns[fn_idx].emit_reg_op(op::LDA, ret_r);
        let end = self.fns[fn_idx].pc();
        self.fns[fn_idx].patch_jump(done, end);
        self.fns[fn_idx].free_to(ret_r);
        Ok(())
    }

    #[inline(never)]
    fn emit_for_in_of(
        &mut self,
        fn_idx: usize,
        left: &ForEachLeft,
        right: &Expr,
        body: &Stmt,
        is_of: bool,
        is_await: bool,
    ) -> Result<(), CompileError> {
        let labels = core::mem::take(&mut self.fns[fn_idx].pending_labels);
        if is_await {
            let src_reg = self.fns[fn_idx].alloc_reg()?;
            let sym_reg = self.fns[fn_idx].alloc_reg()?;
            let method_reg = self.fns[fn_idx].alloc_reg()?;
            let iter_reg = self.fns[fn_idx].alloc_reg()?;
            let val_reg = self.fns[fn_idx].alloc_reg()?;
            let mode_reg = self.fns[fn_idx].alloc_reg()?;
            let res_reg = self.fns[fn_idx].alloc_reg()?;
            self.emit_expr(fn_idx, right)?;
            self.fns[fn_idx].emit_reg_op(op::STA, src_reg);
            let a_sym = self.atoms.intern_str("Symbol")?;
            let a_aiter = self.atoms.intern_str("asyncIterator")?;
            let a_next = self.atoms.intern_str("next")?;
            let a_done = self.atoms.intern_str("done")?;
            let a_value = self.atoms.intern_str("value")?;
            self.fns[fn_idx].emit_u16_idx_op(op::LOAD_GLOBAL, a_sym);
            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_aiter);
            self.fns[fn_idx].emit_reg_op(op::STA, sym_reg);
            self.fns[fn_idx].emit_reg_op(op::GET_ELEM, src_reg);
            self.fns[fn_idx].emit_reg_op(op::STA, method_reg);
            self.fns[fn_idx].emit_op(op::LD_NULL);
            self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
            self.fns[fn_idx].emit_reg_op(op::LDA, method_reg);
            self.fns[fn_idx].emit_reg_op(op::EQ, val_reg);
            let jmp_sync = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
            // Async iterator protocol: it = src[Symbol.asyncIterator]()
            self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, method_reg, src_reg, 0);
            self.fns[fn_idx].emit_reg_op(op::STA, iter_reg);
            self.fns[fn_idx].emit_op(op::LD_TRUE);
            self.fns[fn_idx].emit_reg_op(op::STA, mode_reg);
            let jmp_loop = self.fns[fn_idx].emit_jump(op::JMP);
            let sync_lbl = self.fns[fn_idx].pc();
            self.fns[fn_idx].patch_jump(jmp_sync, sync_lbl);
            self.fns[fn_idx].emit_reg_op(op::LDA, src_reg);
            self.fns[fn_idx].emit_reg_op(op::FOR_OF_INIT, iter_reg);
            self.fns[fn_idx].emit_op(op::LD_FALSE);
            self.fns[fn_idx].emit_reg_op(op::STA, mode_reg);
            let head = self.fns[fn_idx].pc();
            self.fns[fn_idx].patch_jump(jmp_loop, head);
            self.fns[fn_idx].loops.push(LoopCtx {
                labels,
                breaks: Vec::new(),
                continues: Vec::new(),
                is_switch: false,
                is_block: false,
            });
            self.fns[fn_idx].emit_reg_op(op::LDA, mode_reg);
            let jmp_sync_step = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
            self.fns[fn_idx].emit_reg_op(op::LDA, iter_reg);
            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_next);
            self.fns[fn_idx].emit_reg_op(op::STA, method_reg);
            self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, method_reg, iter_reg, 0);
            self.fns[fn_idx].emit_op(op::AWAIT);
            self.fns[fn_idx].emit_reg_op(op::STA, res_reg);
            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_done);
            let exit_async = self.fns[fn_idx].emit_jump(op::JMP_TRUE);
            self.fns[fn_idx].emit_reg_op(op::LDA, res_reg);
            self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, a_value);
            self.fns[fn_idx].emit_op(op::AWAIT);
            self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
            let jmp_body = self.fns[fn_idx].emit_jump(op::JMP);
            let sync_step = self.fns[fn_idx].pc();
            self.fns[fn_idx].patch_jump(jmp_sync_step, sync_step);
            self.fns[fn_idx].emit_reg_reg(op::FOR_OF_NEXT, iter_reg, val_reg);
            let exit_sync = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
            self.fns[fn_idx].emit_reg_op(op::LDA, val_reg);
            self.fns[fn_idx].emit_op(op::AWAIT);
            self.fns[fn_idx].emit_reg_op(op::STA, val_reg);
            let body_lbl = self.fns[fn_idx].pc();
            self.fns[fn_idx].patch_jump(jmp_body, body_lbl);
            self.fns[fn_idx].push_scope();
            match left {
                ForEachLeft::Var { kind, pattern } => {
                    self.predeclare_pattern(fn_idx, pattern, *kind)?;
                    self.emit_pattern_bind(fn_idx, pattern, val_reg, *kind)?;
                }
                ForEachLeft::Expr(e) => {
                    self.emit_assign_target(fn_idx, e, val_reg)?;
                }
            }
            self.emit_stmt(fn_idx, body, false)?;
            self.fns[fn_idx].pop_scope();
            self.fns[fn_idx].emit_jump_to(op::JMP, head);
            let end = self.fns[fn_idx].pc();
            self.fns[fn_idx].patch_jump(exit_async, end);
            self.fns[fn_idx].patch_jump(exit_sync, end);
            if let Some(ctx) = self.fns[fn_idx].loops.pop() {
                for p in ctx.continues {
                    self.fns[fn_idx].patch_jump(p, head);
                }
                for p in ctx.breaks {
                    self.fns[fn_idx].patch_jump(p, end);
                }
            }
            self.fns[fn_idx].free_to(src_reg);
            return Ok(());
        }
        let iter_reg = self.fns[fn_idx].alloc_reg()?;
        let val_reg = self.fns[fn_idx].alloc_reg()?;
        self.emit_expr(fn_idx, right)?;
        self.fns[fn_idx].emit_reg_op(
            if is_of {
                op::FOR_OF_INIT
            } else {
                op::FOR_IN_INIT
            },
            iter_reg,
        );
        let head = self.fns[fn_idx].pc();
        self.fns[fn_idx].loops.push(LoopCtx {
            labels,
            breaks: Vec::new(),
            continues: Vec::new(),
            is_switch: false,
            is_block: false,
        });
        self.fns[fn_idx].emit_reg_reg(
            if is_of {
                op::FOR_OF_NEXT
            } else {
                op::FOR_IN_NEXT
            },
            iter_reg,
            val_reg,
        );
        let exit = self.fns[fn_idx].emit_jump(op::JMP_FALSE);
        self.fns[fn_idx].push_scope();
        match left {
            ForEachLeft::Var { kind, pattern } => {
                self.predeclare_pattern(fn_idx, pattern, *kind)?;
                self.emit_pattern_bind(fn_idx, pattern, val_reg, *kind)?;
            }
            ForEachLeft::Expr(e) => {
                self.emit_assign_target(fn_idx, e, val_reg)?;
            }
        }
        if is_of {
            let loop_idx = self.fns[fn_idx].loops.len() - 1;
            self.fns[fn_idx].active_finally.push(FinallyEntry {
                body: Vec::new(),
                loop_depth: loop_idx,
                close_iter_reg: Some(iter_reg),
            });
        }
        self.emit_stmt(fn_idx, body, false)?;
        if is_of {
            self.fns[fn_idx].active_finally.pop();
        }
        self.fns[fn_idx].pop_scope();
        self.fns[fn_idx].emit_jump_to(op::JMP, head);
        let end = self.fns[fn_idx].pc();
        self.fns[fn_idx].patch_jump(exit, end);
        if let Some(ctx) = self.fns[fn_idx].loops.pop() {
            for p in ctx.continues {
                self.fns[fn_idx].patch_jump(p, head);
            }
            for p in ctx.breaks {
                self.fns[fn_idx].patch_jump(p, end);
            }
        }
        self.fns[fn_idx].free_to(iter_reg);
        Ok(())
    }

    #[inline(never)]
    fn emit_chain_expr(&mut self, fn_idx: usize, expr: &Expr) -> Result<(), CompileError> {
        enum ChainStep<'a> {
            Member(&'a str),
            PrivateMember(&'a str, Span),
            Index(&'a Expr),
            CallMember {
                property: &'a str,
                args: &'a [CallArg],
                span: Span,
            },
            CallPrivate {
                name: &'a str,
                callee_span: Span,
                args: &'a [CallArg],
                span: Span,
            },
            CallIndex {
                index: &'a Expr,
                args: &'a [CallArg],
                span: Span,
            },
            CallPlain {
                args: &'a [CallArg],
                span: Span,
            },
        }
        let mut cur = expr;
        let mut steps: Vec<ChainStep<'_>> = Vec::new();
        loop {
            match &cur.kind {
                ExprKind::Member { object, property } => {
                    steps.push(ChainStep::Member(property));
                    cur = object;
                }
                ExprKind::PrivateMember { object, name } => {
                    steps.push(ChainStep::PrivateMember(name, cur.span));
                    cur = object;
                }
                ExprKind::Index { object, index } => {
                    steps.push(ChainStep::Index(index));
                    cur = object;
                }
                ExprKind::Call { callee, args } => match &callee.kind {
                    ExprKind::Member { object, property } => {
                        steps.push(ChainStep::CallMember {
                            property,
                            args,
                            span: cur.span,
                        });
                        cur = object;
                    }
                    ExprKind::PrivateMember { object, name } => {
                        steps.push(ChainStep::CallPrivate {
                            name,
                            callee_span: callee.span,
                            args,
                            span: cur.span,
                        });
                        cur = object;
                    }
                    ExprKind::Index { object, index } => {
                        steps.push(ChainStep::CallIndex {
                            index,
                            args,
                            span: cur.span,
                        });
                        cur = object;
                    }
                    ExprKind::SuperMember { .. } | ExprKind::SuperIndex { .. } => break,
                    _ => {
                        steps.push(ChainStep::CallPlain {
                            args,
                            span: cur.span,
                        });
                        cur = callee;
                    }
                },
                _ => break,
            }
        }
        if let ExprKind::Call { callee, args } = &cur.kind
            && matches!(
                &callee.kind,
                ExprKind::SuperMember { .. } | ExprKind::SuperIndex { .. }
            )
        {
            let has_spread = args.iter().any(|a| a.is_spread);
            let recv_reg = self.fns[fn_idx].alloc_reg()?;
            if let Some(r) = self.static_this_reg {
                self.fns[fn_idx].emit_reg_op(op::LDA, r);
            } else if self.fns[fn_idx].is_arrow {
                self.emit_load_binding(fn_idx, "\0this")?;
            } else {
                self.fns[fn_idx].emit_op(op::LD_THIS);
            }
            self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
            let callee_reg = match &callee.kind {
                ExprKind::SuperMember { property } => {
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.emit_load_super_target(fn_idx)?;
                    let atom = self.atoms.intern_str(property)?;
                    self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    r
                }
                ExprKind::SuperIndex { index } => {
                    let base_reg = self.fns[fn_idx].alloc_reg()?;
                    self.emit_load_super_target(fn_idx)?;
                    self.fns[fn_idx].emit_reg_op(op::STA, base_reg);
                    let r = self.fns[fn_idx].alloc_reg()?;
                    self.emit_expr(fn_idx, index)?;
                    self.fns[fn_idx].emit_reg_op(op::GET_ELEM, base_reg);
                    self.fns[fn_idx].emit_reg_op(op::STA, r);
                    r
                }
                _ => unreachable!(),
            };
            if has_spread {
                let arr_reg = self.emit_args_array(fn_idx, args)?;
                self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                self.fns[fn_idx].emit_reg_reg(op::CALL_SPREAD, callee_reg, arr_reg);
            } else {
                let argc = u16::try_from(args.len())
                    .map_err(|_| CompileError::resource(cur.span, "demasiados argumentos"))?;
                let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                for (i, a) in args.iter().enumerate() {
                    self.emit_expr(fn_idx, &a.expr)?;
                    self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                }
                self.fns[fn_idx].emit_reg_reg_cnt(op::CALL_METHOD, callee_reg, recv_reg, argc);
            }
            self.fns[fn_idx].free_to(recv_reg);
        } else {
            self.emit_expr(fn_idx, cur)?;
        }
        for step in steps.into_iter().rev() {
            match step {
                ChainStep::Member(property) => {
                    let atom = self.atoms.intern_str(property)?;
                    self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                }
                ChainStep::PrivateMember(name, sp) => {
                    let atom = self.resolve_private_atom(sp, name)?;
                    self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                }
                ChainStep::Index(index) => {
                    let obj_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, obj_reg);
                    self.emit_expr(fn_idx, index)?;
                    self.fns[fn_idx].emit_reg_op(op::GET_ELEM, obj_reg);
                    self.fns[fn_idx].free_to(obj_reg);
                }
                ChainStep::CallMember {
                    property,
                    args,
                    span,
                } => {
                    let recv_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                    let atom = self.atoms.intern_str(property)?;
                    let callee_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                    self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                    self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                    let has_spread = args.iter().any(|a| a.is_spread);
                    if has_spread {
                        let arr_reg = self.emit_args_array(fn_idx, args)?;
                        self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                        self.fns[fn_idx].emit_reg_reg(op::CALL_SPREAD, callee_reg, arr_reg);
                    } else {
                        let argc = u16::try_from(args.len())
                            .map_err(|_| CompileError::resource(span, "demasiados argumentos"))?;
                        let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                        for (i, a) in args.iter().enumerate() {
                            self.emit_expr(fn_idx, &a.expr)?;
                            self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                        }
                        self.fns[fn_idx].emit_reg_reg_cnt(
                            op::CALL_METHOD,
                            callee_reg,
                            recv_reg,
                            argc,
                        );
                    }
                    self.fns[fn_idx].free_to(recv_reg);
                }
                ChainStep::CallPrivate {
                    name,
                    callee_span,
                    args,
                    span,
                } => {
                    let recv_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                    let atom = self.resolve_private_atom(callee_span, name)?;
                    let callee_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                    self.fns[fn_idx].emit_u16_idx_op(op::GET_PROP, atom);
                    self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                    let has_spread = args.iter().any(|a| a.is_spread);
                    if has_spread {
                        let arr_reg = self.emit_args_array(fn_idx, args)?;
                        self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                        self.fns[fn_idx].emit_reg_reg(op::CALL_SPREAD, callee_reg, arr_reg);
                    } else {
                        let argc = u16::try_from(args.len())
                            .map_err(|_| CompileError::resource(span, "demasiados argumentos"))?;
                        let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                        for (i, a) in args.iter().enumerate() {
                            self.emit_expr(fn_idx, &a.expr)?;
                            self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                        }
                        self.fns[fn_idx].emit_reg_reg_cnt(
                            op::CALL_METHOD,
                            callee_reg,
                            recv_reg,
                            argc,
                        );
                    }
                    self.fns[fn_idx].free_to(recv_reg);
                }
                ChainStep::CallIndex { index, args, span } => {
                    let recv_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, recv_reg);
                    let callee_reg = self.fns[fn_idx].alloc_reg()?;
                    self.emit_expr(fn_idx, index)?;
                    self.fns[fn_idx].emit_reg_op(op::GET_ELEM, recv_reg);
                    self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                    let has_spread = args.iter().any(|a| a.is_spread);
                    if has_spread {
                        let arr_reg = self.emit_args_array(fn_idx, args)?;
                        self.fns[fn_idx].emit_reg_op(op::LDA, recv_reg);
                        self.fns[fn_idx].emit_reg_reg(op::CALL_SPREAD, callee_reg, arr_reg);
                    } else {
                        let argc = u16::try_from(args.len())
                            .map_err(|_| CompileError::resource(span, "demasiados argumentos"))?;
                        let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                        for (i, a) in args.iter().enumerate() {
                            self.emit_expr(fn_idx, &a.expr)?;
                            self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                        }
                        self.fns[fn_idx].emit_reg_reg_cnt(
                            op::CALL_METHOD,
                            callee_reg,
                            recv_reg,
                            argc,
                        );
                    }
                    self.fns[fn_idx].free_to(recv_reg);
                }
                ChainStep::CallPlain { args, span } => {
                    let callee_reg = self.fns[fn_idx].alloc_reg()?;
                    self.fns[fn_idx].emit_reg_op(op::STA, callee_reg);
                    let has_spread = args.iter().any(|a| a.is_spread);
                    if has_spread {
                        let arr_reg = self.emit_args_array(fn_idx, args)?;
                        self.fns[fn_idx].emit_op(op::LD_UNDEF);
                        self.fns[fn_idx].emit_reg_reg(op::CALL_SPREAD, callee_reg, arr_reg);
                    } else {
                        let argc = u16::try_from(args.len())
                            .map_err(|_| CompileError::resource(span, "demasiados argumentos"))?;
                        let base = self.fns[fn_idx].alloc_contiguous(argc)?;
                        for (i, a) in args.iter().enumerate() {
                            self.emit_expr(fn_idx, &a.expr)?;
                            self.fns[fn_idx].emit_reg_op(op::STA, base + i as u16);
                        }
                        self.fns[fn_idx].emit_reg_op(op::LDA, callee_reg);
                        let call_base = if argc == 0 {
                            self.fns[fn_idx].alloc_reg()?
                        } else {
                            base
                        };
                        self.fns[fn_idx].emit_reg_cnt(op::CALL, call_base, argc);
                    }
                    self.fns[fn_idx].free_to(callee_reg);
                }
            }
        }
        Ok(())
    }

    fn emit_args_array(&mut self, fn_idx: usize, args: &[CallArg]) -> Result<u16, CompileError> {
        let arr_reg = self.fns[fn_idx].alloc_reg()?;
        self.fns[fn_idx].emit_op(op::NEW_ARRAY);
        self.fns[fn_idx].emit_reg_op(op::STA, arr_reg);
        for a in args {
            self.emit_expr(fn_idx, &a.expr)?;
            if a.is_spread {
                self.fns[fn_idx].emit_reg_op(op::ARRAY_SPREAD, arr_reg);
            } else {
                self.fns[fn_idx].emit_reg_op(op::ARRAY_PUSH, arr_reg);
            }
        }
        Ok(arr_reg)
    }
}

fn is_proto_key(key: &PropKey) -> bool {
    match key {
        PropKey::Ident(s) => s == "__proto__",
        PropKey::String(JsLitStr(units)) => {
            units.len() == 9 && units.iter().copied().eq("__proto__".encode_utf16())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use negu_bytecode::{decode_and_verify, opcodes};

    fn decode_ops(src: &str, fn_idx: usize) -> Vec<(u8, Vec<u8>)> {
        let nbc = crate::compile_to_nbc(src, crate::CompileOptions { emit_debug: false })
            .expect("compile");
        let vm = decode_and_verify(&nbc).expect("verify");
        let fd = &vm.functions()[fn_idx];
        let code = &vm.code()[fd.code_offset as usize..(fd.code_offset + fd.code_len) as usize];
        let mut pc = 0usize;
        let mut out = Vec::new();
        while pc < code.len() {
            let (opcode, wide) = if code[pc] == op::WIDE {
                pc += 1;
                let o = code[pc];
                pc += 1;
                (o, true)
            } else {
                let o = code[pc];
                pc += 1;
                (o, false)
            };
            let spec = opcodes::spec(opcode).expect("spec");
            let len = opcodes::operands_len(spec, wide);
            out.push((opcode, code[pc..pc + len].to_vec()));
            pc += len;
        }
        out
    }

    #[test]
    fn peephole_elides_redundant_loads_after_store_and_dead_epilogue() {
        // Closure mutating captured upvalue: STORE_UPVAL u; LOAD_UPVAL u should collapse.
        let ops = decode_ops(
            "function mk(){let n=0;return function(){return n=n+1;};}",
            2,
        );
        let has_store_load_upval = ops
            .windows(2)
            .any(|w| w[0].0 == op::STORE_UPVAL && w[1].0 == op::LOAD_UPVAL && w[0].1 == w[1].1);
        assert!(
            !has_store_load_upval,
            "redundant STORE_UPVAL+LOAD_UPVAL: {ops:?}"
        );
        assert_eq!(ops.last().map(|x| x.0), Some(op::RET));
        assert_ne!(
            ops.get(ops.len().saturating_sub(2)).map(|x| x.0),
            Some(op::LD_UNDEF),
            "dead LD_UNDEF;RET epilogue kept: {ops:?}"
        );

        // Straight-line local STA/LDA elimination.
        let f_ops = decode_ops("function f(a){let x; return x = a + 1;}", 1);
        let has_sta_lda = f_ops
            .windows(2)
            .any(|w| w[0].0 == op::STA && w[1].0 == op::LDA && w[0].1 == w[1].1);
        assert!(!has_sta_lda, "redundant STA+LDA: {f_ops:?}");

        // Captured variable in same frame uses STORE_CELL; LOAD_CELL.
        let c_ops = decode_ops(
            "function outer(){let x=1; x=2; return function(){return x;};}",
            1,
        );
        let has_store_load_cell = c_ops
            .windows(2)
            .any(|w| w[0].0 == op::STORE_CELL && w[1].0 == op::LOAD_CELL && w[0].1 == w[1].1);
        assert!(
            !has_store_load_cell,
            "redundant STORE_CELL+LOAD_CELL: {c_ops:?}"
        );

        // Conditional return must keep trailing LD_UNDEF; RET.
        let cond_ops = decode_ops("function g(c){if(c) return 1;}", 1);
        assert_eq!(cond_ops.last().map(|x| x.0), Some(op::RET));
        assert_eq!(
            cond_ops.get(cond_ops.len().saturating_sub(2)).map(|x| x.0),
            Some(op::LD_UNDEF),
            "conditional return dropped fallback epilogue: {cond_ops:?}"
        );
    }

    #[test]
    fn peephole_preserves_jump_targets_and_global_loads() {
        // STORE_GLOBAL must NEVER elide a subsequent LOAD_GLOBAL.
        let g_ops = decode_ops("var g = 0; function f(v){ g = v; return g; }", 1);
        assert!(
            g_ops.iter().any(|x| x.0 == op::STORE_GLOBAL),
            "expected STORE_GLOBAL: {g_ops:?}"
        );
        assert!(
            g_ops.iter().any(|x| x.0 == op::LOAD_GLOBAL),
            "LOAD_GLOBAL was erroneously elided: {g_ops:?}"
        );

        // Control-flow boundaries invalidate peephole state cleanly and verify.
        for src in [
            "function f(c){let x=1; if(c){x=2;} return x;}",
            "function f(n){let x=0; while(n-->0){x=n;} return x;}",
            "function f(){let x=0; try{x=1; throw 0;}catch(e){return x;} return x;}",
        ] {
            let ops = decode_ops(src, 1);
            assert_eq!(ops.last().map(|x| x.0), Some(op::RET));
        }

        // Direct unit check on FnBuilder invalidation across pc()/patch_jump/push_exception.
        let mut fb = FnBuilder::new(NO_ATOM, 0, 0, None, false, false, FxHashSet::default());
        fb.emit_reg_op(op::STA, 0);
        let _ = fb.pc();
        fb.emit_reg_op(op::LDA, 0);
        assert!(fb.code.windows(2).any(|w| w == [op::LDA, 0]));

        let mut fb2 = FnBuilder::new(NO_ATOM, 0, 0, None, false, false, FxHashSet::default());
        let jmp = fb2.emit_jump(op::JMP);
        fb2.emit_reg_op(op::STA, 1);
        fb2.patch_jump(jmp, 0);
        fb2.emit_reg_op(op::LDA, 1);
        assert!(fb2.code.windows(2).any(|w| w == [op::LDA, 1]));

        let mut fb3 = FnBuilder::new(NO_ATOM, 0, 0, None, false, false, FxHashSet::default());
        fb3.emit_reg_op(op::STA, 2);
        fb3.push_exception(ExceptionHandler {
            try_start: 0,
            try_end: 1,
            handler_pc: 2,
            catch_reg: 0,
            kind: HandlerKind::Catch,
        });
        fb3.emit_reg_op(op::LDA, 2);
        assert!(fb3.code.windows(2).any(|w| w == [op::LDA, 2]));
    }
}
