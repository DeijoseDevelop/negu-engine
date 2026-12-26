//! Shapes (clases ocultas) y atributos de propiedad (especificación §15).
//!
//! Cada objeto almacena hasta `INLINE_SLOTS` propiedades junto a la cabecera
//! para maximizar localidad de caché; el resto vive en `overflow` o en modo
//! diccionario cuando se supera `DICT_THRESHOLD`.

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::ObjectHandle;
use crate::atom::AtomId;

/// Número de slots almacenados inline en cada `HeapObject`.
pub const INLINE_SLOTS: usize = 4;

/// Umbral a partir del cual una `Shape` pasa a modo diccionario.
pub const DICT_THRESHOLD: usize = 64;

/// Identificador opaco de 32 bits de una `Shape`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShapeId(pub u32);

/// Atributos ECMA-262 empaquetados en 1 byte.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PropertyAttrs(pub u8);

impl PropertyAttrs {
    pub const WRITABLE: u8 = 1 << 0;
    pub const ENUMERABLE: u8 = 1 << 1;
    pub const CONFIGURABLE: u8 = 1 << 2;
    pub const ACCESSOR: u8 = 1 << 3;

    pub const DATA_DEFAULT: Self = Self(Self::WRITABLE | Self::ENUMERABLE | Self::CONFIGURABLE);
    pub const NON_ENUM: Self = Self(Self::WRITABLE | Self::CONFIGURABLE);
    pub const READONLY: Self = Self(Self::ENUMERABLE);

    #[inline]
    pub const fn is_writable(self) -> bool {
        (self.0 & Self::WRITABLE) != 0
    }

    #[inline]
    pub const fn is_enumerable(self) -> bool {
        (self.0 & Self::ENUMERABLE) != 0
    }

    #[inline]
    pub const fn is_configurable(self) -> bool {
        (self.0 & Self::CONFIGURABLE) != 0
    }

    #[inline]
    pub const fn is_accessor(self) -> bool {
        (self.0 & Self::ACCESSOR) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyDescriptor {
    pub name: AtomId,
    pub slot: u32,
    pub attrs: PropertyAttrs,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub prototype: Option<ObjectHandle>,
    pub properties: Vec<PropertyDescriptor>,
    pub transitions: BTreeMap<(AtomId, PropertyAttrs), ShapeId>,
    pub is_dictionary: bool,
    pub next_slot: u32,
    pub free_slots: Vec<u32>,
    pub dict_index: Option<BTreeMap<AtomId, usize>>,
}

impl Shape {
    pub fn empty(prototype: Option<ObjectHandle>) -> Self {
        Self {
            prototype,
            properties: Vec::new(),
            transitions: BTreeMap::new(),
            is_dictionary: false,
            next_slot: 0,
            free_slots: Vec::new(),
            dict_index: None,
        }
    }

    pub fn rebuild_dict_index(&mut self) {
        let mut map = BTreeMap::new();
        for (idx, p) in self.properties.iter().enumerate() {
            map.insert(p.name, idx);
        }
        self.dict_index = Some(map);
    }

    pub fn alloc_slot(&mut self) -> u32 {
        if let Some(s) = self.free_slots.pop() {
            s
        } else {
            let s = self.next_slot;
            self.next_slot = self.next_slot.saturating_add(1);
            s
        }
    }

    #[inline]
    pub fn lookup(&self, name: AtomId) -> Option<PropertyDescriptor> {
        if let Some(map) = &self.dict_index {
            map.get(&name)
                .and_then(|&i| self.properties.get(i).copied())
        } else {
            self.properties.iter().copied().find(|p| p.name == name)
        }
    }

    #[inline]
    pub fn prop_count(&self) -> usize {
        self.properties.len()
    }
}

/// Tabla de formas (`Shape`) con árbol de transiciones compartidas y caché de
/// formas raíz por prototipo.
#[derive(Debug)]
pub struct ShapeTable {
    shapes: Vec<Shape>,
    proto_roots: BTreeMap<Option<u32>, ShapeId>,
}

impl Default for ShapeTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapeTable {
    pub fn new() -> Self {
        let mut proto_roots = BTreeMap::new();
        proto_roots.insert(None, ShapeId(0));
        Self {
            shapes: alloc::vec![Shape::empty(None)],
            proto_roots,
        }
    }

    #[inline]
    pub fn root(&self) -> ShapeId {
        ShapeId(0)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.shapes.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    pub fn create_with_proto(&mut self, prototype: Option<ObjectHandle>) -> ShapeId {
        let key = prototype.map(|h| h.0);
        if let Some(&existing) = self.proto_roots.get(&key) {
            return existing;
        }
        let id = ShapeId(self.shapes.len() as u32);
        self.shapes.push(Shape::empty(prototype));
        self.proto_roots.insert(key, id);
        id
    }

    #[inline]
    pub fn get(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.get(id.0 as usize)
    }

    #[inline]
    pub fn get_mut(&mut self, id: ShapeId) -> Option<&mut Shape> {
        self.shapes.get_mut(id.0 as usize)
    }

    /// Registra una shape derivada nueva sin mutar entradas compartidas en `proto_roots`.
    pub fn alloc_shape(&mut self, shape: Shape) -> ShapeId {
        let id = ShapeId(self.shapes.len() as u32);
        self.shapes.push(shape);
        id
    }

    pub fn set_prototype(&mut self, id: ShapeId, prototype: Option<ObjectHandle>) -> ShapeId {
        if let Some(s) = self.shapes.get(id.0 as usize)
            && s.prototype == prototype
        {
            return id;
        }
        let mut cloned = match self.shapes.get(id.0 as usize) {
            Some(s) => s.clone(),
            None => return id,
        };
        cloned.prototype = prototype;
        cloned.transitions.clear();
        let new_id = ShapeId(self.shapes.len() as u32);
        self.shapes.push(cloned);
        new_id
    }

    /// Añade una propiedad devolviendo `(nueva_shape, slot_asignado)`.
    /// Reutiliza la transición existente cuando dos objetos añaden las
    /// mismas propiedades en el mismo orden.
    pub fn transition_add(
        &mut self,
        id: ShapeId,
        name: AtomId,
        attrs: PropertyAttrs,
    ) -> Option<(ShapeId, u32)> {
        if let Some(existing) = self
            .shapes
            .get(id.0 as usize)?
            .transitions
            .get(&(name, attrs))
        {
            let slot = self.shapes.get(existing.0 as usize)?.lookup(name)?.slot;
            return Some((*existing, slot));
        }
        let is_dict = self.shapes.get(id.0 as usize)?.is_dictionary;
        if is_dict {
            let shape = self.shapes.get_mut(id.0 as usize)?;
            if let Some(desc) = shape.lookup(name) {
                return Some((id, desc.slot));
            }
            let slot = shape.alloc_slot();
            let idx = shape.properties.len();
            shape
                .properties
                .push(PropertyDescriptor { name, slot, attrs });
            if let Some(map) = &mut shape.dict_index {
                map.insert(name, idx);
            } else {
                shape.rebuild_dict_index();
            }
            return Some((id, slot));
        }
        let base = self.shapes.get(id.0 as usize)?;
        if let Some(desc) = base.lookup(name) {
            return Some((id, desc.slot));
        }
        let slot = base.properties.len() as u32;
        let mut props = base.properties.clone();
        props.push(PropertyDescriptor { name, slot, attrs });
        let become_dict = props.len() >= DICT_THRESHOLD;
        let mut new_shape = Shape {
            prototype: base.prototype,
            properties: props,
            transitions: BTreeMap::new(),
            is_dictionary: become_dict,
            next_slot: slot.saturating_add(1),
            free_slots: Vec::new(),
            dict_index: None,
        };
        if become_dict {
            new_shape.rebuild_dict_index();
        }
        let new_id = ShapeId(self.shapes.len() as u32);
        self.shapes.push(new_shape);
        if !become_dict && let Some(parent) = self.shapes.get_mut(id.0 as usize) {
            parent.transitions.insert((name, attrs), new_id);
        }
        Some((new_id, slot))
    }

    pub fn estimated_bytes(&self) -> usize {
        self.shapes
            .iter()
            .map(|s| {
                core::mem::size_of::<Shape>()
                    + s.properties.len() * core::mem::size_of::<PropertyDescriptor>()
                    + s.transitions.len() * 32
                    + s.free_slots.len() * core::mem::size_of::<u32>()
                    + s.dict_index.as_ref().map_or(0, |m| m.len() * 32)
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_transition_shapes_for_identical_property_orders() {
        let mut table = ShapeTable::new();
        let root = table.root();
        let x = AtomId(1);
        let y = AtomId(2);
        let (s1, slot_x1) = table
            .transition_add(root, x, PropertyAttrs::DATA_DEFAULT)
            .unwrap();
        let (s2, slot_x2) = table
            .transition_add(root, x, PropertyAttrs::DATA_DEFAULT)
            .unwrap();
        assert_eq!(s1, s2);
        assert_eq!(slot_x1, 0);
        assert_eq!(slot_x2, 0);
        let (s3, slot_y) = table
            .transition_add(s1, y, PropertyAttrs::DATA_DEFAULT)
            .unwrap();
        assert_eq!(slot_y, 1);
        assert_eq!(table.get(s3).unwrap().prop_count(), 2);
        assert_eq!(table.get(s3).unwrap().lookup(y).unwrap().slot, 1);
    }

    #[test]
    fn switches_to_dictionary_mode_past_threshold() {
        let mut table = ShapeTable::new();
        let mut cur = table.root();
        for i in 0..DICT_THRESHOLD {
            cur = table
                .transition_add(cur, AtomId(i as u32), PropertyAttrs::DATA_DEFAULT)
                .unwrap()
                .0;
        }
        assert!(table.get(cur).unwrap().is_dictionary);
    }

    #[test]
    fn reuses_root_shape_for_identical_prototype() {
        let mut table = ShapeTable::new();
        let p1 = Some(ObjectHandle(7));
        let p2 = Some(ObjectHandle(8));
        let s1 = table.create_with_proto(p1);
        let s2 = table.create_with_proto(p1);
        let s3 = table.create_with_proto(p2);
        assert_eq!(s1, s2);
        assert_ne!(s1, s3);
    }

    #[test]
    fn dictionary_shape_adds_and_reuses_slots_in_place() {
        let mut table = ShapeTable::new();
        let mut cur = table.root();
        let count = 8_000u32;
        for i in 0..count {
            let (next, slot) = table
                .transition_add(cur, AtomId(i), PropertyAttrs::DATA_DEFAULT)
                .unwrap();
            assert_eq!(slot, i);
            cur = next;
        }
        let shape = table.get(cur).unwrap();
        assert!(shape.is_dictionary);
        assert_eq!(shape.prop_count(), count as usize);
        assert_eq!(shape.lookup(AtomId(7_999)).unwrap().slot, 7_999);
        assert_eq!(table.len(), DICT_THRESHOLD + 1);

        // Simula delete + re-add reutilizando free_slots sin escanear propiedades.
        let shape_mut = table.get_mut(cur).unwrap();
        let removed_slot = shape_mut.lookup(AtomId(100)).unwrap().slot;
        shape_mut.properties.retain(|p| p.name != AtomId(100));
        shape_mut.free_slots.push(removed_slot);
        shape_mut.rebuild_dict_index();
        let (after, reused) = table
            .transition_add(cur, AtomId(99_999), PropertyAttrs::DATA_DEFAULT)
            .unwrap();
        assert_eq!(after, cur);
        assert_eq!(reused, removed_slot);
        assert_eq!(
            table
                .get(after)
                .unwrap()
                .lookup(AtomId(99_999))
                .unwrap()
                .slot,
            removed_slot
        );
    }
}
