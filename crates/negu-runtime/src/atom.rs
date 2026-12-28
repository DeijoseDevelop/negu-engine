//! Tabla de átomos internados (`AtomId(u32)`) para nombres de propiedades y
//! símbolos estáticos (`ADR-0008`, especificación §15 y §19).

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::SymbolId;
use crate::string::JsString;

/// Identificador opaco de 32 bits de una cadena internada.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AtomId(pub u32);

/// Átomos predefinidos de capa 1 (los índices coinciden con el orden en
/// `AtomTable::with_builtins`).
pub mod well_known {
    use super::AtomId;

    pub const LENGTH: AtomId = AtomId(0);
    pub const PROTOTYPE: AtomId = AtomId(1);
    pub const CONSTRUCTOR: AtomId = AtomId(2);
    pub const PROTO: AtomId = AtomId(3);
    pub const MESSAGE: AtomId = AtomId(4);
    pub const NAME: AtomId = AtomId(5);
    pub const VALUE: AtomId = AtomId(6);
    pub const TO_STRING: AtomId = AtomId(7);
    pub const VALUE_OF: AtomId = AtomId(8);
    pub const HAS_OWN_PROPERTY: AtomId = AtomId(9);
    pub const CALL: AtomId = AtomId(10);
    pub const APPLY: AtomId = AtomId(11);
    pub const EMPTY: AtomId = AtomId(12);

    pub const ALL: [&str; 13] = [
        "length",
        "prototype",
        "constructor",
        "__proto__",
        "message",
        "name",
        "value",
        "toString",
        "valueOf",
        "hasOwnProperty",
        "call",
        "apply",
        "",
    ];
}

#[inline]
pub fn fnv1a_utf16(units: &[u16]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &u in units {
        hash ^= u as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[inline]
pub fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Tabla de átomos `no_std` sin dependencias externas.
///
/// Soporta internado por contenido exacto `JsString` (incluyendo *lone
/// surrogates* UTF-16) y consulta por `&str`.
#[derive(Debug, Default)]
pub struct AtomTable {
    entries: Vec<JsString>,
    by_hash: BTreeMap<u64, Vec<AtomId>>,
    symbol_atoms: BTreeMap<SymbolId, AtomId>,
    atom_symbol: Vec<Option<SymbolId>>,
    static_count: usize,
}

impl AtomTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtins() -> Self {
        let mut table = Self::new();
        for name in well_known::ALL {
            table.intern_str(name);
        }
        table.static_count = table.entries.len();
        table
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn static_count(&self) -> usize {
        self.static_count
    }

    #[inline]
    pub fn get(&self, id: AtomId) -> Option<&JsString> {
        self.entries.get(id.0 as usize)
    }

    pub fn get_utf8_lossy(&self, id: AtomId) -> Option<String> {
        self.get(id).map(JsString::to_utf8_lossy)
    }

    fn lookup_ascii(&self, bytes: &[u8]) -> Option<AtomId> {
        let hash = fnv1a_bytes(bytes);
        let bucket = self.by_hash.get(&hash)?;
        bucket.iter().copied().find(|&id| {
            !self.is_symbol_atom(id)
                && matches!(&self.entries[id.0 as usize], JsString::Latin1(b) if b.as_slice() == bytes)
        })
    }

    pub fn intern_str(&mut self, text: &str) -> AtomId {
        if text.is_ascii()
            && let Some(id) = self.lookup_ascii(text.as_bytes())
        {
            return id;
        }
        self.intern_js(JsString::from_utf8(text))
    }

    pub fn intern_symbol(&mut self, sym: SymbolId) -> AtomId {
        if let Some(&id) = self.symbol_atoms.get(&sym) {
            return id;
        }
        let id = AtomId(self.entries.len() as u32);
        self.entries.push(JsString::from_utf8(""));
        self.atom_symbol.push(Some(sym));
        self.symbol_atoms.insert(sym, id);
        id
    }

    #[inline]
    pub fn symbol_of(&self, id: AtomId) -> Option<SymbolId> {
        self.atom_symbol.get(id.0 as usize).copied().flatten()
    }

    #[inline]
    pub fn is_symbol_atom(&self, id: AtomId) -> bool {
        self.symbol_of(id).is_some()
    }

    /// Identifica átomos internos de campos/métodos `#privados` (`ADR-0028`).
    /// Prefijo `"\0#"` para no colisionar con identificadores JS visibles.
    #[inline]
    pub fn is_private_atom(&self, id: AtomId) -> bool {
        if self.is_symbol_atom(id) {
            return false;
        }
        let Some(s) = self.entries.get(id.0 as usize) else {
            return false;
        };
        match s {
            JsString::Latin1(b) => b.len() >= 2 && b[0] == 0 && b[1] == b'#',
            JsString::Utf16(u) => u.len() >= 2 && u[0] == 0 && u[1] == b'#' as u16,
        }
    }

    pub fn intern_js(&mut self, s: JsString) -> AtomId {
        let hash = s.hash_fnv1a();
        if let Some(bucket) = self.by_hash.get(&hash) {
            for &id in bucket {
                if !self.is_symbol_atom(id) && self.entries[id.0 as usize] == s {
                    return id;
                }
            }
        }
        let id = AtomId(self.entries.len() as u32);
        self.entries.push(s);
        self.atom_symbol.push(None);
        self.by_hash.entry(hash).or_default().push(id);
        id
    }

    pub fn lookup_str(&self, text: &str) -> Option<AtomId> {
        if text.is_ascii() {
            return self.lookup_ascii(text.as_bytes());
        }
        let needle = JsString::from_utf8(text);
        self.lookup_js(&needle)
    }

    pub fn lookup_js(&self, s: &JsString) -> Option<AtomId> {
        let hash = s.hash_fnv1a();
        let bucket = self.by_hash.get(&hash)?;
        bucket
            .iter()
            .copied()
            .find(|&id| !self.is_symbol_atom(id) && self.entries[id.0 as usize] == *s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_match_well_known_ids_and_deduplicate() {
        let mut atoms = AtomTable::with_builtins();
        assert_eq!(atoms.intern_str("length"), well_known::LENGTH);
        assert_eq!(atoms.intern_str("prototype"), well_known::PROTOTYPE);
        assert_eq!(atoms.intern_str(""), well_known::EMPTY);
        let before = atoms.len();
        let a1 = atoms.intern_str("onClick");
        let a2 = atoms.intern_str("onClick");
        assert_eq!(a1, a2);
        assert_eq!(atoms.len(), before + 1);
        assert_eq!(atoms.lookup_str("onClick"), Some(a1));
        assert_eq!(atoms.lookup_str("missing"), None);
    }

    #[test]
    fn distinguishes_lone_surrogates_in_atom_table() {
        let mut atoms = AtomTable::new();
        let hi = atoms.intern_js(JsString::from_utf16(&[0xD800]));
        let lo = atoms.intern_js(JsString::from_utf16(&[0xDC00]));
        assert_ne!(hi, lo);
        assert_eq!(atoms.intern_js(JsString::from_utf16(&[0xD800])), hi);
    }

    #[test]
    fn ascii_lookup_and_intern_hit_without_allocating_duplicates() {
        let mut atoms = AtomTable::with_builtins();
        let before = atoms.len();
        let id = atoms.intern_str("customKey");
        assert_eq!(atoms.lookup_str("customKey"), Some(id));
        assert_eq!(atoms.intern_str("customKey"), id);
        assert_eq!(atoms.lookup_str("missingKey"), None);
        assert_eq!(atoms.len(), before + 1);
    }
}
