//! Tabla de átomos internados (`AtomId(u32)`) para nombres de propiedades y
//! símbolos estáticos (`ADR-0008`, especificación §15 y §19).

extern crate alloc;

use alloc::boxed::Box;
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

const EMPTY_SLOT: u32 = u32::MAX;
const ATOM_FLAG_SYMBOL: u8 = 1 << 0;
const ATOM_FLAG_PRIVATE: u8 = 1 << 1;

#[derive(Debug, Default)]
struct AtomSymbolMaps {
    symbol_atoms: BTreeMap<SymbolId, AtomId>,
    atom_to_symbol: BTreeMap<AtomId, SymbolId>,
}

fn is_private_js_string(s: &JsString) -> bool {
    match s {
        JsString::Latin1(b) => b.len() >= 2 && b[0] == 0 && b[1] == b'#',
        JsString::Utf16(u) => u.len() >= 2 && u[0] == 0 && u[1] == b'#' as u16,
    }
}

/// Tabla de átomos `no_std` sin dependencias externas con índice abierto plano.
///
/// Soporta internado por contenido exacto `JsString` (incluyendo *lone
/// surrogates* UTF-16), consulta por `&str` y comprobaciones O(1) por `flags`.
#[derive(Debug, Default)]
pub struct AtomTable {
    entries: Vec<JsString>,
    hashes: Vec<u64>,
    flags: Vec<u8>,
    slots: Vec<u32>,
    non_symbol_count: usize,
    symbols: Option<Box<AtomSymbolMaps>>,
    static_count: usize,
}

impl AtomTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtins() -> Self {
        Self::with_builtins_capacity(well_known::ALL.len())
    }

    pub fn with_builtins_capacity(expected_atoms: usize) -> Self {
        let cap = expected_atoms.max(well_known::ALL.len());
        let min_slots = ((cap.saturating_mul(10)) / 7).saturating_add(1);
        let slot_cap = min_slots.max(32).next_power_of_two();
        let mut table = Self {
            entries: Vec::with_capacity(cap),
            hashes: Vec::with_capacity(cap),
            flags: Vec::with_capacity(cap),
            slots: alloc::vec![EMPTY_SLOT; slot_cap],
            non_symbol_count: 0,
            symbols: None,
            static_count: 0,
        };
        for name in well_known::ALL {
            table.intern_str(name);
        }
        table.static_count = table.entries.len();
        table
    }

    fn grow_slots(&mut self) {
        let new_len = if self.slots.is_empty() {
            32
        } else {
            self.slots.len() * 2
        };
        let mut new_slots = alloc::vec![EMPTY_SLOT; new_len];
        let mask = new_len - 1;
        for &raw in &self.slots {
            if raw != EMPTY_SLOT {
                let mut idx = (self.hashes[raw as usize] as usize) & mask;
                while new_slots[idx] != EMPTY_SLOT {
                    idx = (idx + 1) & mask;
                }
                new_slots[idx] = raw;
            }
        }
        self.slots = new_slots;
    }

    fn insert_slot(&mut self, id: u32, hash: u64) {
        if self.slots.is_empty() || (self.non_symbol_count + 1) * 10 >= self.slots.len() * 7 {
            self.grow_slots();
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        while self.slots[idx] != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = id;
        self.non_symbol_count += 1;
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
        if self.slots.is_empty() {
            return None;
        }
        let hash = fnv1a_bytes(bytes);
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let raw = self.slots[idx];
            if raw == EMPTY_SLOT {
                return None;
            }
            let pos = raw as usize;
            if self.hashes[pos] == hash
                && matches!(&self.entries[pos], JsString::Latin1(b) if b.as_slice() == bytes)
            {
                return Some(AtomId(raw));
            }
            idx = (idx + 1) & mask;
        }
    }

    pub fn intern_str(&mut self, text: &str) -> AtomId {
        if text.is_ascii()
            && let Some(id) = self.lookup_ascii(text.as_bytes())
        {
            return id;
        }
        self.intern_js(JsString::from_utf8(text))
    }

    /// Interna una secuencia Latin-1 sin clonar cuando ya existe en la tabla.
    pub fn intern_latin1_slice(&mut self, bytes: &[u8]) -> AtomId {
        let hash = fnv1a_bytes(bytes);
        if !self.slots.is_empty() {
            let mask = self.slots.len() - 1;
            let mut idx = (hash as usize) & mask;
            loop {
                let raw = self.slots[idx];
                if raw == EMPTY_SLOT {
                    break;
                }
                let pos = raw as usize;
                if self.hashes[pos] == hash
                    && matches!(&self.entries[pos], JsString::Latin1(b) if b.as_slice() == bytes)
                {
                    return AtomId(raw);
                }
                idx = (idx + 1) & mask;
            }
        }
        let s = JsString::from_latin1(bytes.to_vec());
        let raw = self.entries.len() as u32;
        let flag = if is_private_js_string(&s) {
            ATOM_FLAG_PRIVATE
        } else {
            0
        };
        self.entries.push(s);
        self.hashes.push(hash);
        self.flags.push(flag);
        self.insert_slot(raw, hash);
        AtomId(raw)
    }

    pub fn intern_symbol(&mut self, sym: SymbolId) -> AtomId {
        if let Some(m) = &self.symbols
            && let Some(&id) = m.symbol_atoms.get(&sym)
        {
            return id;
        }
        let id = AtomId(self.entries.len() as u32);
        self.entries.push(JsString::from_utf8(""));
        self.hashes.push(0);
        self.flags.push(ATOM_FLAG_SYMBOL);
        let maps = self
            .symbols
            .get_or_insert_with(|| Box::new(AtomSymbolMaps::default()));
        maps.atom_to_symbol.insert(id, sym);
        maps.symbol_atoms.insert(sym, id);
        id
    }

    #[inline]
    pub fn symbol_of(&self, id: AtomId) -> Option<SymbolId> {
        if !self.is_symbol_atom(id) {
            return None;
        }
        self.symbols
            .as_ref()
            .and_then(|m| m.atom_to_symbol.get(&id).copied())
    }

    #[inline]
    pub fn is_symbol_atom(&self, id: AtomId) -> bool {
        (self.flags.get(id.0 as usize).copied().unwrap_or(0) & ATOM_FLAG_SYMBOL) != 0
    }

    /// Identifica átomos internos de campos/métodos `#privados` (`ADR-0028`).
    /// Prefijo `"\0#"` para no colisionar con identificadores JS visibles.
    #[inline]
    pub fn is_private_atom(&self, id: AtomId) -> bool {
        (self.flags.get(id.0 as usize).copied().unwrap_or(0) & ATOM_FLAG_PRIVATE) != 0
    }

    pub fn intern_js(&mut self, s: JsString) -> AtomId {
        let hash = s.hash_fnv1a();
        if !self.slots.is_empty() {
            let mask = self.slots.len() - 1;
            let mut idx = (hash as usize) & mask;
            loop {
                let raw = self.slots[idx];
                if raw == EMPTY_SLOT {
                    break;
                }
                let pos = raw as usize;
                if self.hashes[pos] == hash && self.entries[pos] == s {
                    return AtomId(raw);
                }
                idx = (idx + 1) & mask;
            }
        }
        let raw = self.entries.len() as u32;
        let flag = if is_private_js_string(&s) {
            ATOM_FLAG_PRIVATE
        } else {
            0
        };
        self.entries.push(s);
        self.hashes.push(hash);
        self.flags.push(flag);
        self.insert_slot(raw, hash);
        AtomId(raw)
    }

    pub fn lookup_str(&self, text: &str) -> Option<AtomId> {
        if text.is_ascii() {
            return self.lookup_ascii(text.as_bytes());
        }
        let needle = JsString::from_utf8(text);
        self.lookup_js(&needle)
    }

    pub fn lookup_js(&self, s: &JsString) -> Option<AtomId> {
        if self.slots.is_empty() {
            return None;
        }
        let hash = s.hash_fnv1a();
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let raw = self.slots[idx];
            if raw == EMPTY_SLOT {
                return None;
            }
            let pos = raw as usize;
            if self.hashes[pos] == hash && self.entries[pos] == *s {
                return Some(AtomId(raw));
            }
            idx = (idx + 1) & mask;
        }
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

    #[test]
    fn rehashes_open_table_and_isolates_symbols() {
        let mut atoms = AtomTable::with_builtins();
        let mut ids = Vec::new();
        for i in 0..250u32 {
            let key = alloc::format!("k_{i}");
            ids.push((key.clone(), atoms.intern_str(&key)));
        }
        let s1 = atoms.intern_symbol(SymbolId(1));
        let s2 = atoms.intern_symbol(SymbolId(2));
        assert_eq!(atoms.symbol_of(s1), Some(SymbolId(1)));
        assert_eq!(atoms.symbol_of(s2), Some(SymbolId(2)));
        assert_eq!(atoms.intern_symbol(SymbolId(1)), s1);
        assert_ne!(atoms.intern_str(""), s1);
        for (k, id) in ids {
            assert_eq!(atoms.lookup_str(&k), Some(id));
            assert_eq!(atoms.intern_str(&k), id);
            assert!(!atoms.is_symbol_atom(id));
        }
    }

    #[test]
    fn flags_classify_private_and_symbol_atoms() {
        let mut atoms = AtomTable::with_builtins();
        let p_l1 = atoms.intern_str("\0#x");
        let p_u16 = atoms.intern_str("\0#😀");
        let hash_only = atoms.intern_str("#x");
        let nul_only = atoms.intern_str("\0");
        let sym = atoms.intern_symbol(SymbolId(7));

        assert!(atoms.is_private_atom(p_l1));
        assert!(!atoms.is_symbol_atom(p_l1));
        assert!(atoms.is_private_atom(p_u16));
        assert!(!atoms.is_symbol_atom(p_u16));
        assert!(!atoms.is_private_atom(hash_only));
        assert!(!atoms.is_private_atom(nul_only));
        assert!(atoms.is_symbol_atom(sym));
        assert!(!atoms.is_private_atom(sym));
        assert_eq!(atoms.symbol_of(sym), Some(SymbolId(7)));
        assert_eq!(atoms.symbol_of(p_l1), None);
    }
}
