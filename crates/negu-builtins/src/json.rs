//! `JSON.parse` y `JSON.stringify` con límite de profundidad, detección de
//! ciclos y contabilidad de presupuesto/OOM (`especificación v4.0 §20`, `ADR-0010`).

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use negu_gc::{CombinedRoots, Heap, ObjectKind, TraceRoots};
use negu_runtime::{AtomTable, JsErrorKind, ObjectHandle, Value, format_number_js};

use crate::{BuiltinError, Intrinsics};

const MAX_JSON_DEPTH: usize = 256;

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
    budget: &'a mut usize,
    pinned: Vec<Value>,
    str_buf: String,
}

impl<'a> Parser<'a> {
    fn tick(&mut self) -> Result<(), BuiltinError> {
        if *self.budget == 0 {
            return Err(BuiltinError::BudgetExceeded);
        }
        *self.budget -= 1;
        Ok(())
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(
        &mut self,
        heap: &mut Heap,
        atoms: &mut AtomTable,
        intrinsics: &Intrinsics,
        roots: &dyn TraceRoots,
    ) -> Result<Value, BuiltinError> {
        self.tick()?;
        self.skip_ws();
        match self.peek() {
            Some(b'n') => self.expect_bytes(b"null").map(|()| Value::NULL),
            Some(b't') => self.expect_bytes(b"true").map(|()| Value::TRUE),
            Some(b'f') => self.expect_bytes(b"false").map(|()| Value::FALSE),
            Some(b'"') => {
                self.parse_string_into()?;
                let r = CombinedRoots {
                    outer: roots,
                    local: &self.pinned,
                };
                Ok(Value::from_string(heap.alloc_str(&self.str_buf, &r)?))
            }
            Some(b'[') => self.parse_array(heap, atoms, intrinsics, roots),
            Some(b'{') => self.parse_object(heap, atoms, intrinsics, roots),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            _ => Err(BuiltinError::Throw(
                JsErrorKind::SyntaxError,
                "token JSON inesperado",
            )),
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), BuiltinError> {
        if self.bytes[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(())
        } else {
            Err(BuiltinError::Throw(
                JsErrorKind::SyntaxError,
                "literal JSON inválido",
            ))
        }
    }

    fn parse_string_into(&mut self) -> Result<(), BuiltinError> {
        self.pos += 1; // '"'
        self.str_buf.clear();
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            match b {
                b'"' => return Ok(()),
                b'\\' => {
                    let esc = *self.bytes.get(self.pos).ok_or(BuiltinError::Throw(
                        JsErrorKind::SyntaxError,
                        "escape JSON incompleto",
                    ))?;
                    self.pos += 1;
                    match esc {
                        b'"' => self.str_buf.push('"'),
                        b'\\' => self.str_buf.push('\\'),
                        b'/' => self.str_buf.push('/'),
                        b'b' => self.str_buf.push('\x08'),
                        b'f' => self.str_buf.push('\x0c'),
                        b'n' => self.str_buf.push('\n'),
                        b'r' => self.str_buf.push('\r'),
                        b't' => self.str_buf.push('\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.pos..self.pos + 4).ok_or(
                                BuiltinError::Throw(
                                    JsErrorKind::SyntaxError,
                                    "escape \\u incompleto",
                                ),
                            )?;
                            self.pos += 4;
                            let text = core::str::from_utf8(hex).map_err(|_| {
                                BuiltinError::Throw(JsErrorKind::SyntaxError, "hex inválido")
                            })?;
                            let code = u32::from_str_radix(text, 16).map_err(|_| {
                                BuiltinError::Throw(JsErrorKind::SyntaxError, "hex inválido")
                            })?;
                            self.str_buf
                                .push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        _ => {
                            return Err(BuiltinError::Throw(
                                JsErrorKind::SyntaxError,
                                "escape JSON inválido",
                            ));
                        }
                    }
                }
                c if c < 0x20 => {
                    return Err(BuiltinError::Throw(
                        JsErrorKind::SyntaxError,
                        "carácter de control sin escapar en JSON",
                    ));
                }
                _ => {
                    let start = self.pos - 1;
                    while self.pos < self.bytes.len()
                        && self.bytes[self.pos] >= 0x20
                        && self.bytes[self.pos] != b'"'
                        && self.bytes[self.pos] != b'\\'
                    {
                        self.pos += 1;
                    }
                    let slice =
                        core::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| {
                            BuiltinError::Throw(JsErrorKind::SyntaxError, "UTF-8 inválido en JSON")
                        })?;
                    self.str_buf.push_str(slice);
                }
            }
        }
        Err(BuiltinError::Throw(
            JsErrorKind::SyntaxError,
            "cadena JSON sin cierre",
        ))
    }

    fn parse_number(&mut self) -> Result<Value, BuiltinError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => {
                return Err(BuiltinError::Throw(
                    JsErrorKind::SyntaxError,
                    "número JSON inválido",
                ));
            }
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(BuiltinError::Throw(
                    JsErrorKind::SyntaxError,
                    "fracción JSON inválida",
                ));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(BuiltinError::Throw(
                    JsErrorKind::SyntaxError,
                    "exponente JSON inválido",
                ));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = core::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| BuiltinError::Throw(JsErrorKind::SyntaxError, "número JSON inválido"))?;
        if !is_float && let Ok(i) = text.parse::<i32>() {
            return Ok(Value::from_int32(i));
        }
        let n = text
            .parse::<f64>()
            .map_err(|_| BuiltinError::Throw(JsErrorKind::SyntaxError, "número JSON inválido"))?;
        Ok(Value::from_f64(n))
    }

    fn parse_array(
        &mut self,
        heap: &mut Heap,
        atoms: &mut AtomTable,
        intrinsics: &Intrinsics,
        roots: &dyn TraceRoots,
    ) -> Result<Value, BuiltinError> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err(BuiltinError::Throw(
                JsErrorKind::RangeError,
                "profundidad JSON excedida",
            ));
        }
        self.depth += 1;
        self.pos += 1; // '['
        let arr = heap.alloc_array(
            Some(intrinsics.array_proto),
            &CombinedRoots {
                outer: roots,
                local: &self.pinned,
            },
        )?;
        let mark = self.pinned.len();
        self.pinned.push(Value::from_object(arr));
        let res = (|| {
            self.skip_ws();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(Value::from_object(arr));
            }
            loop {
                let val = self.parse_value(heap, atoms, intrinsics, roots)?;
                let val_mark = self.pinned.len();
                self.pinned.push(val);
                let push_res = heap.array_push(
                    arr,
                    val,
                    &CombinedRoots {
                        outer: roots,
                        local: &self.pinned,
                    },
                );
                self.pinned.truncate(val_mark);
                push_res?;
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b']') => {
                        self.pos += 1;
                        return Ok(Value::from_object(arr));
                    }
                    _ => {
                        return Err(BuiltinError::Throw(
                            JsErrorKind::SyntaxError,
                            "se esperaba ',' o ']'",
                        ));
                    }
                }
            }
        })();
        self.pinned.truncate(mark);
        self.depth -= 1;
        res
    }

    fn parse_object(
        &mut self,
        heap: &mut Heap,
        atoms: &mut AtomTable,
        intrinsics: &Intrinsics,
        roots: &dyn TraceRoots,
    ) -> Result<Value, BuiltinError> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err(BuiltinError::Throw(
                JsErrorKind::RangeError,
                "profundidad JSON excedida",
            ));
        }
        self.depth += 1;
        self.pos += 1; // '{'
        let obj = heap.alloc_ordinary(
            Some(intrinsics.object_proto),
            &CombinedRoots {
                outer: roots,
                local: &self.pinned,
            },
        )?;
        let mark = self.pinned.len();
        self.pinned.push(Value::from_object(obj));
        let res = (|| {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(Value::from_object(obj));
            }
            loop {
                self.skip_ws();
                if self.peek() != Some(b'"') {
                    return Err(BuiltinError::Throw(
                        JsErrorKind::SyntaxError,
                        "se esperaba clave JSON entre comillas",
                    ));
                }
                self.parse_string_into()?;
                let atom = atoms.intern_str(&self.str_buf);
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return Err(BuiltinError::Throw(
                        JsErrorKind::SyntaxError,
                        "se esperaba ':'",
                    ));
                }
                self.pos += 1;
                let val = self.parse_value(heap, atoms, intrinsics, roots)?;
                let val_mark = self.pinned.len();
                self.pinned.push(val);
                let set_res = heap.set_property(
                    obj,
                    atom,
                    val,
                    &CombinedRoots {
                        outer: roots,
                        local: &self.pinned,
                    },
                );
                self.pinned.truncate(val_mark);
                set_res?;
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b'}') => {
                        self.pos += 1;
                        return Ok(Value::from_object(obj));
                    }
                    _ => {
                        return Err(BuiltinError::Throw(
                            JsErrorKind::SyntaxError,
                            "se esperaba ',' o '}'",
                        ));
                    }
                }
            }
        })();
        self.pinned.truncate(mark);
        self.depth -= 1;
        res
    }
}

pub fn parse(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    intrinsics: &Intrinsics,
    input: &str,
    budget: &mut usize,
    roots: &dyn TraceRoots,
) -> Result<Value, BuiltinError> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
        depth: 0,
        budget,
        pinned: Vec::new(),
        str_buf: String::new(),
    };
    let val = parser.parse_value(heap, atoms, intrinsics, roots)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(BuiltinError::Throw(
            JsErrorKind::SyntaxError,
            "contenido extra tras valor JSON",
        ));
    }
    Ok(val)
}

pub fn push_escaped_str(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn stringify_value(
    heap: &Heap,
    atoms: &AtomTable,
    val: Value,
    stack: &mut Vec<ObjectHandle>,
    out: &mut String,
    budget: &mut usize,
) -> Result<(), BuiltinError> {
    if *budget == 0 {
        return Err(BuiltinError::BudgetExceeded);
    }
    *budget -= 1;

    if val.is_null() || val.is_undefined() {
        out.push_str("null");
    } else if let Some(b) = val.as_bool() {
        out.push_str(if b { "true" } else { "false" });
    } else if let Some(n) = val.as_number() {
        if n.is_finite() {
            out.push_str(&format_number_js(n));
        } else {
            out.push_str("null");
        }
    } else if val.is_bigint() {
        return Err(BuiltinError::Throw(
            JsErrorKind::TypeError,
            "no se puede serializar BigInt en JSON",
        ));
    } else if let Some(sh) = val.as_string() {
        let s = heap.get_string(sh)?;
        push_escaped_str(out, &s.to_utf8_lossy());
    } else if let Some(oh) = val.as_object() {
        if stack.contains(&oh) {
            return Err(BuiltinError::Throw(
                JsErrorKind::TypeError,
                "estructura JSON circular",
            ));
        }
        if stack.len() >= MAX_JSON_DEPTH {
            return Err(BuiltinError::Throw(
                JsErrorKind::RangeError,
                "profundidad JSON excedida",
            ));
        }
        stack.push(oh);
        let obj = heap.get_object(oh)?;
        match &obj.kind {
            ObjectKind::Array(arr) => {
                out.push('[');
                for i in 0..arr.len() {
                    if i > 0 {
                        out.push(',');
                    }
                    stringify_value(heap, atoms, arr.get(i), stack, out, budget)?;
                }
                out.push(']');
            }
            ObjectKind::HostObject(h) if h.callable => out.push_str("null"),
            ObjectKind::Ordinary
            | ObjectKind::Error(_)
            | ObjectKind::Map(_)
            | ObjectKind::Set(_)
            | ObjectKind::WeakMap(_)
            | ObjectKind::WeakSet(_)
            | ObjectKind::WeakRef(_)
            | ObjectKind::FinalizationRegistry(_)
            | ObjectKind::ArrayBuffer(_)
            | ObjectKind::SharedArrayBuffer(_)
            | ObjectKind::TypedArray(_)
            | ObjectKind::DataView(_)
            | ObjectKind::HostObject(_)
            | ObjectKind::RegExp(_)
            | ObjectKind::Promise(_)
            | ObjectKind::Generator(_) => {
                out.push('{');
                let keys = heap.own_enumerable_keys(oh, atoms)?;
                let mut first = true;
                for atom in keys {
                    if atoms.is_symbol_atom(atom) || atoms.is_private_atom(atom) {
                        continue;
                    }
                    let prop_val = heap.get_own_property(oh, atom)?.unwrap_or(Value::UNDEFINED);
                    if prop_val.is_undefined() || prop_val.is_symbol() {
                        continue;
                    }
                    if let Some(poh) = prop_val.as_object()
                        && let Ok(po) = heap.get_object(poh)
                        && match &po.kind {
                            ObjectKind::Function(_) | ObjectKind::BoundFunction(_) => true,
                            ObjectKind::HostObject(h) => h.callable,
                            _ => false,
                        }
                    {
                        continue;
                    }
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    let key_name = atoms.get_utf8_lossy(atom).unwrap_or_default();
                    push_escaped_str(out, &key_name);
                    out.push(':');
                    stringify_value(heap, atoms, prop_val, stack, out, budget)?;
                }
                out.push('}');
            }
            ObjectKind::PrimitiveWrapper(prim) => {
                stringify_value(heap, atoms, *prim, stack, out, budget)?;
            }
            ObjectKind::Proxy {
                target, revoked, ..
            } => {
                if *revoked {
                    return Err(BuiltinError::Throw(
                        JsErrorKind::TypeError,
                        "Proxy revocado",
                    ));
                }
                stringify_value(heap, atoms, Value::from_object(*target), stack, out, budget)?;
            }
            ObjectKind::Function(_)
            | ObjectKind::BoundFunction(_)
            | ObjectKind::Accessor(_)
            | ObjectKind::Upvalue(_) => out.push_str("null"),
        }
        stack.pop();
    } else {
        out.push_str("null");
    }
    Ok(())
}

pub fn stringify(
    heap: &Heap,
    atoms: &AtomTable,
    val: Value,
    budget: &mut usize,
) -> Result<String, BuiltinError> {
    let mut out = String::new();
    let mut stack = Vec::new();
    stringify_value(heap, atoms, val, &mut stack, &mut out, budget)?;
    Ok(out)
}
