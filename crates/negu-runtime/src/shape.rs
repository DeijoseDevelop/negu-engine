//! Shapes (clases ocultas) y atributos de propiedad (especificación §15).
//!
//! Cada objeto almacena hasta `INLINE_SLOTS` propiedades junto a la cabecera
//! para maximizar localidad de caché; el resto vive en `overflow` o en modo
//! diccionario cuando se supera `DICT_THRESHOLD`.

extern crate alloc;

use alloc::boxed::Box;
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

/// Tabla compacta de transiciones salientes: evita reservar un `BTreeMap`
/// cuando una `Shape` tiene cero o una transición (`Y2`).
#[derive(Clone, Debug, Default)]
pub enum ShapeTransitions {
    #[default]
    Empty,
    One((AtomId, PropertyAttrs), ShapeId),
    Many(Box<BTreeMap<(AtomId, PropertyAttrs), ShapeId>>),
}

impl ShapeTransitions {
    #[inline]
    pub fn get(&self, key: &(AtomId, PropertyAttrs)) -> Option<&ShapeId> {
        match self {
            Self::Empty => None,
            Self::One(k, v) => (k == key).then_some(v),
            Self::Many(m) => m.get(key),
        }
    }

    pub fn insert(&mut self, key: (AtomId, PropertyAttrs), val: ShapeId) {
        match self {
            Self::Empty => *self = Self::One(key, val),
            Self::One(k, v) => {
                if *k == key {
                    *v = val;
                } else {
                    let mut m = BTreeMap::new();
                    m.insert(*k, *v);
                    m.insert(key, val);
                    *self = Self::Many(Box::new(m));
                }
            }
            Self::Many(m) => {
                m.insert(key, val);
            }
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        *self = Self::Empty;
    }

    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::One(..) => 1,
            Self::Many(m) => m.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DictState {
    pub free_slots: Vec<u32>,
    pub index: BTreeMap<AtomId, usize>,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub prototype: Option<ObjectHandle>,
    pub properties: Vec<PropertyDescriptor>,
    pub transitions: ShapeTransitions,
    pub is_dictionary: bool,
    pub next_slot: u32,
    pub dict: Option<Box<DictState>>,
}

impl Shape {
    pub fn empty(prototype: Option<ObjectHandle>) -> Self {
        Self {
            prototype,
            properties: Vec::new(),
            transitions: ShapeTransitions::Empty,
            is_dictionary: false,
            next_slot: 0,
            dict: None,
        }
    }

    pub fn push_free_slot(&mut self, slot: u32) {
        self.dict
            .get_or_insert_with(|| Box::new(DictState::default()))
            .free_slots
            .push(slot);
    }

    pub fn rebuild_dict_index(&mut self) {
        let mut map = BTreeMap::new();
        for (idx, p) in self.properties.iter().enumerate() {
            map.insert(p.name, idx);
        }
        self.dict
            .get_or_insert_with(|| Box::new(DictState::default()))
            .index = map;
    }

    pub fn alloc_slot(&mut self) -> u32 {
        if let Some(d) = self.dict.as_mut()
            && let Some(s) = d.free_slots.pop()
        {
            s
        } else {
            let s = self.next_slot;
            self.next_slot = self.next_slot.saturating_add(1);
            s
        }
    }

    #[inline]
    pub fn lookup(&self, name: AtomId) -> Option<PropertyDescriptor> {
        if let Some(d) = &self.dict
            && !d.index.is_empty()
        {
            d.index
                .get(&name)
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
    max_shapes: Option<usize>,
    proto_roots: BTreeMap<Option<u32>, ShapeId>,
}

impl Default for ShapeTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapeTable {
    /// Capacidad de vectores y contenido útil de mapas, sin nodos del asignador.
    pub fn indirect_storage_bytes(&self) -> usize {
        self.proto_roots.len() * size_of::<(Option<u32>, ShapeId)>()
            + self
                .shapes
                .iter()
                .map(|s| {
                    s.properties.capacity() * size_of::<PropertyDescriptor>()
                        + s.transitions.len() * size_of::<((AtomId, PropertyAttrs), ShapeId)>()
                        + s.dict.as_ref().map_or(0, |d| {
                            size_of::<DictState>()
                                + d.free_slots.capacity() * size_of::<u32>()
                                + d.index.len() * size_of::<(AtomId, usize)>()
                        })
                })
                .sum::<usize>()
    }

    pub fn new() -> Self {
        let mut proto_roots = BTreeMap::new();
        proto_roots.insert(None, ShapeId(0));
        Self {
            max_shapes: None,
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

    #[allow(clippy::result_unit_err)]
    pub fn with_fixed_capacity(max_shapes: usize) -> Result<Self, ()> {
        if max_shapes == 0 || max_shapes > u32::MAX as usize {
            return Err(());
        }
        let mut shapes = Vec::new();
        shapes.try_reserve_exact(max_shapes).map_err(|_| ())?;
        shapes.push(Shape::empty(None));
        Ok(Self {
            shapes,
            max_shapes: Some(max_shapes),
            proto_roots: BTreeMap::from([(None, ShapeId(0))]),
        })
    }
    pub fn storage_bytes(&self) -> usize {
        self.shapes.capacity() * core::mem::size_of::<Shape>()
    }

    pub fn reserve_exact_bootstrap(&mut self, count: usize) {
        if self.max_shapes.is_none() && self.shapes.len() < count {
            let _ = self.shapes.try_reserve_exact(count - self.shapes.len());
        }
    }
    pub fn try_create_with_proto(&mut self, prototype: Option<ObjectHandle>) -> Option<ShapeId> {
        let key = prototype.map(|h| h.0);
        if let Some(&existing) = self.proto_roots.get(&key) {
            return Some(existing);
        }
        let id = self.try_alloc_shape(Shape::empty(prototype))?;
        self.proto_roots.insert(key, id);
        Some(id)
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
    pub fn try_alloc_shape(&mut self, shape: Shape) -> Option<ShapeId> {
        if self.max_shapes.is_some_and(|n| self.len() >= n) {
            return None;
        }
        self.shapes.try_reserve(1).ok()?;
        let id = ShapeId(u32::try_from(self.len()).ok()?);
        self.shapes.push(shape);
        Some(id)
    }

    pub fn try_set_prototype(
        &mut self,
        id: ShapeId,
        prototype: Option<ObjectHandle>,
    ) -> Option<ShapeId> {
        if let Some(s) = self.shapes.get(id.0 as usize) {
            if s.prototype == prototype {
                return Some(id);
            }
            if s.properties.is_empty() && !s.is_dictionary {
                return self.try_create_with_proto(prototype);
            }
        }
        let mut cloned = self.get(id)?.clone();
        cloned.prototype = prototype;
        cloned.transitions.clear();
        self.try_alloc_shape(cloned)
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
            if let Some(d) = &mut shape.dict {
                d.index.insert(name, idx);
            } else if shape.properties.len() >= DICT_THRESHOLD {
                shape.rebuild_dict_index();
            }
            return Some((id, slot));
        }
        let base = self.shapes.get(id.0 as usize)?;
        if let Some(desc) = base.lookup(name) {
            return Some((id, desc.slot));
        }
        let slot = base.properties.len() as u32;
        let mut props = Vec::with_capacity(base.properties.len() + 1);
        props.extend_from_slice(&base.properties);
        props.push(PropertyDescriptor { name, slot, attrs });
        let become_dict = props.len() >= DICT_THRESHOLD;
        let mut new_shape = Shape {
            prototype: base.prototype,
            properties: props,
            transitions: ShapeTransitions::Empty,
            is_dictionary: become_dict,
            next_slot: slot.saturating_add(1),
            dict: None,
        };
        if become_dict {
            new_shape.rebuild_dict_index();
        }
        let new_id = self.try_alloc_shape(new_shape)?;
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
                    + s.dict.as_ref().map_or(0, |d| {
                        core::mem::size_of::<DictState>()
                            + d.free_slots.len() * core::mem::size_of::<u32>()
                            + d.index.len() * 32
                    })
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
        let s1 = table.try_create_with_proto(p1).unwrap();
        let s2 = table.try_create_with_proto(p1).unwrap();
        let s3 = table.try_create_with_proto(p2).unwrap();
        assert_eq!(s1, s2);
        assert_ne!(s1, s3);
    }

    #[test]
    fn try_set_prototype_reuses_proto_root_for_empty_shape() {
        let mut table = ShapeTable::new();
        let root = table.root();
        let p = Some(ObjectHandle(42));
        let a = table.try_set_prototype(root, p).unwrap();
        let b = table.try_set_prototype(root, p).unwrap();
        assert_eq!(a, b);
        assert_eq!(table.try_create_with_proto(p).unwrap(), a);
        assert_eq!(table.len(), 2);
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
        shape_mut.push_free_slot(removed_slot);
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
