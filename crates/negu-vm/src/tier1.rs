//! Nivel de ejecución adaptativo T1 (`ADR-0020`, especificación v4.0 §§10–11).
//!
//! Mantiene tablas laterales mutables por instancia (el bytecode `.nbc` sigue
//! siendo 100% inmutable y compartible entre hilos/contextos). Todas las cachés
//! inline (ICs) están acotadas estrictamente por `ic_budget_bytes` y usan
//! invalidación global `proto_epoch` ante mutaciones de prototipos.
//! `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use negu_runtime::{ObjectHandle, ShapeId};

/// Presupuesto por defecto de tablas laterales T1 por contexto (256 KiB).
pub const DEFAULT_IC_BUDGET_BYTES: usize = 256 * 1024;
const POLY_CAP: usize = 4;

/// Nivel de ejecución seleccionado para un `VmContext`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionTier {
    /// Intérprete puro de referencia (oráculo diferencial).
    T0,
    /// Intérprete con rutas rápidas `Int32`, arrays densos e inline caches laterales.
    #[default]
    T1,
}

#[derive(Clone, Copy, Debug)]
pub enum PropIcKind {
    Empty,
    GetOwn {
        dict_epoch: u64,
        entries: [(u32, u16); POLY_CAP],
        len: u8,
    },
    GetProto {
        entries: [(u32, u32, u32, u16); 2],
        len: u8,
        epoch: u64,
    },
    SetOwn {
        dict_epoch: u64,
        entries: [(u32, u16); POLY_CAP],
        len: u8,
    },
    SetTransition {
        epoch: u64,
        from_shape: u32,
        to_shape: u32,
        slot: u16,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct PropIcSlot {
    pub tag: u64,
    pub kind: PropIcKind,
}

impl PropIcSlot {
    const EMPTY: Self = Self {
        tag: 0,
        kind: PropIcKind::Empty,
    };
}

/// Estado lateral T1 por instancia de `VmContext`.
#[derive(Debug)]
pub struct Tier1State {
    enabled: bool,
    ic_budget_bytes: usize,
    mask: usize,
    slots: Vec<PropIcSlot>,
    fn_calls: Vec<Vec<u32>>,
    loop_hits: u64,
}

impl Tier1State {
    pub fn new(tier: ExecutionTier, ic_budget_bytes: usize) -> Self {
        let enabled = tier == ExecutionTier::T1;
        let slot_size = core::mem::size_of::<PropIcSlot>().max(1);
        let max_slots = if enabled {
            ic_budget_bytes / slot_size
        } else {
            0
        };
        let cap = if max_slots == 0 {
            0
        } else {
            let mut p = 1usize;
            while p.saturating_mul(2) <= max_slots {
                p *= 2;
            }
            p
        };
        Self {
            enabled,
            ic_budget_bytes,
            mask: cap.saturating_sub(1),
            slots: vec![PropIcSlot::EMPTY; cap],
            fn_calls: Vec::new(),
            loop_hits: 0,
        }
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    #[inline]
    pub fn tier(&self) -> ExecutionTier {
        if self.enabled {
            ExecutionTier::T1
        } else {
            ExecutionTier::T0
        }
    }

    #[inline]
    pub fn ic_budget_bytes(&self) -> usize {
        self.ic_budget_bytes
    }

    #[inline]
    pub fn ic_table_bytes(&self) -> usize {
        self.slots.len() * core::mem::size_of::<PropIcSlot>()
    }

    #[inline]
    pub fn loop_hits(&self) -> u64 {
        self.loop_hits
    }

    #[inline]
    pub fn record_back_edge(&mut self) {
        if self.enabled {
            self.loop_hits = self.loop_hits.wrapping_add(1);
        }
    }

    pub fn register_module(&mut self, fn_count: usize) {
        if self.enabled {
            self.fn_calls.push(vec![0u32; fn_count]);
        }
    }

    pub fn register_or_reuse_module(&mut self, mod_id: u32, fn_count: usize) {
        if !self.enabled {
            return;
        }
        let idx = mod_id as usize;
        if idx >= self.fn_calls.len() {
            self.fn_calls.resize_with(idx + 1, Vec::new);
        }
        self.fn_calls[idx] = vec![0u32; fn_count];
    }

    pub fn invalidate_module(&mut self, mod_id: u32) {
        if !self.enabled {
            return;
        }
        if let Some(fns) = self.fn_calls.get_mut(mod_id as usize) {
            fns.clear();
        }
        let mod_bits = (mod_id as u64) & 0x0007_ffff;
        for slot in &mut self.slots {
            if slot.tag != 0 && ((slot.tag & !(1u64 << 63)) >> 44) == mod_bits {
                *slot = PropIcSlot::EMPTY;
            }
        }
    }

    #[inline]
    pub fn record_call(&mut self, mod_id: u32, fn_idx: u32) {
        if self.enabled
            && let Some(fns) = self.fn_calls.get_mut(mod_id as usize)
            && let Some(cnt) = fns.get_mut(fn_idx as usize)
        {
            *cnt = cnt.saturating_add(1);
        }
    }

    #[inline]
    fn site_key(mod_id: u32, fn_idx: u32, pc: usize) -> (usize, u64) {
        let raw_tag = (((mod_id as u64) & 0x0007_ffff) << 44)
            ^ (((fn_idx as u64) & 0x003f_ffff) << 22)
            ^ (pc as u64 & 0x003f_ffff)
            | (1u64 << 63);
        let h = raw_tag.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
        (h as usize, raw_tag)
    }

    #[inline]
    pub fn lookup_get(
        &self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        recv_shape: ShapeId,
        proto_epoch: u64,
    ) -> Option<GetIcHit> {
        if !self.enabled || self.slots.is_empty() {
            return None;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let slot = self.slots[h & self.mask];
        if slot.tag != tag {
            return None;
        }
        match slot.kind {
            PropIcKind::GetOwn {
                entries,
                len,
                dict_epoch,
            } if dict_epoch == 0 || dict_epoch == proto_epoch => {
                for &(sh, prop_slot) in &entries[..len as usize] {
                    if sh == recv_shape.0 {
                        return Some(GetIcHit::Own(prop_slot as usize));
                    }
                }
                None
            }
            PropIcKind::GetProto {
                entries,
                len,
                epoch,
            } if epoch == proto_epoch => {
                entries[..len as usize]
                    .iter()
                    .find_map(|&(shape, holder, holder_shape, slot)| {
                        (shape == recv_shape.0).then_some(GetIcHit::Proto {
                            holder: ObjectHandle(holder),
                            holder_shape: ShapeId(holder_shape),
                            slot: slot as usize,
                        })
                    })
            }
            _ => None,
        }
    }

    #[inline]
    pub fn record_get_own(
        &mut self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        shape: ShapeId,
        slot: u16,
        dict_epoch: u64,
    ) {
        if !self.enabled || self.slots.is_empty() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let entry = &mut self.slots[h & self.mask];
        if entry.tag == tag
            && let PropIcKind::GetOwn {
                entries,
                len,
                dict_epoch: old,
            } = &mut entry.kind
            && *old == dict_epoch
        {
            for &(sh, _) in &entries[..*len as usize] {
                if sh == shape.0 {
                    return;
                }
            }
            if (*len as usize) < POLY_CAP {
                entries[*len as usize] = (shape.0, slot);
                *len += 1;
            }
            return;
        }
        let mut entries = [(0u32, 0u16); POLY_CAP];
        entries[0] = (shape.0, slot);
        *entry = PropIcSlot {
            tag,
            kind: PropIcKind::GetOwn {
                entries,
                len: 1,
                dict_epoch,
            },
        };
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn record_get_proto(
        &mut self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        recv_shape: ShapeId,
        holder: ObjectHandle,
        holder_shape: ShapeId,
        slot: u16,
        epoch: u64,
    ) {
        if !self.enabled || self.slots.is_empty() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let site = &mut self.slots[h & self.mask];
        let entry = (recv_shape.0, holder.0, holder_shape.0, slot);
        let mut entries = [entry; 2];
        let mut len = 1;
        if site.tag == tag
            && let PropIcKind::GetProto {
                entries: old,
                len: count,
                epoch: prev,
            } = site.kind
            && prev == epoch
            && let Some(other) = old[..count as usize].iter().find(|e| e.0 != recv_shape.0)
        {
            entries[1] = *other;
            len = 2;
        }
        *site = PropIcSlot {
            tag,
            kind: PropIcKind::GetProto {
                entries,
                len,
                epoch,
            },
        };
    }

    #[inline]
    pub fn lookup_set(
        &self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        recv_shape: ShapeId,
        proto_epoch: u64,
    ) -> Option<SetIcHit> {
        if !self.enabled || self.slots.is_empty() {
            return None;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let slot = self.slots[h & self.mask];
        if slot.tag != tag {
            return None;
        }
        match slot.kind {
            PropIcKind::SetOwn {
                entries,
                len,
                dict_epoch,
            } if dict_epoch == 0 || dict_epoch == proto_epoch => {
                for &(sh, prop_slot) in &entries[..len as usize] {
                    if sh == recv_shape.0 {
                        return Some(SetIcHit::Own(prop_slot as usize));
                    }
                }
                None
            }
            PropIcKind::SetTransition {
                epoch,
                from_shape,
                to_shape,
                slot,
            } if epoch == proto_epoch && from_shape == recv_shape.0 => Some(SetIcHit::Transition {
                to_shape: ShapeId(to_shape),
                slot: slot as usize,
            }),
            _ => None,
        }
    }

    #[inline]
    pub fn record_set_own(
        &mut self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        shape: ShapeId,
        slot: u16,
        dict_epoch: u64,
    ) {
        if !self.enabled || self.slots.is_empty() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let entry = &mut self.slots[h & self.mask];
        if entry.tag == tag
            && let PropIcKind::SetOwn {
                entries,
                len,
                dict_epoch: old,
            } = &mut entry.kind
            && *old == dict_epoch
        {
            for &(sh, _) in &entries[..*len as usize] {
                if sh == shape.0 {
                    return;
                }
            }
            if (*len as usize) < POLY_CAP {
                entries[*len as usize] = (shape.0, slot);
                *len += 1;
            }
            return;
        }
        let mut entries = [(0u32, 0u16); POLY_CAP];
        entries[0] = (shape.0, slot);
        *entry = PropIcSlot {
            tag,
            kind: PropIcKind::SetOwn {
                entries,
                len: 1,
                dict_epoch,
            },
        };
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn record_set_transition(
        &mut self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        from_shape: ShapeId,
        to_shape: ShapeId,
        slot: u16,
        dict_epoch: u64,
    ) {
        if !self.enabled || self.slots.is_empty() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        self.slots[h & self.mask] = PropIcSlot {
            tag,
            kind: PropIcKind::SetTransition {
                epoch: dict_epoch,
                from_shape: from_shape.0,
                to_shape: to_shape.0,
                slot,
            },
        };
    }
}

#[derive(Clone, Copy, Debug)]
pub enum GetIcHit {
    Own(usize),
    Proto {
        holder: ObjectHandle,
        holder_shape: ShapeId,
        slot: usize,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum SetIcHit {
    Own(usize),
    Transition { to_shape: ShapeId, slot: usize },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_prototype_receivers_share_a_site_until_epoch_changes() {
        let mut state = Tier1State::new(ExecutionTier::T1, DEFAULT_IC_BUDGET_BYTES);
        for id in [2, 4, 2] {
            state.record_get_proto(0, 0, 5, ShapeId(id), ObjectHandle(id + 1), ShapeId(8), 1, 7);
        }
        for id in [2, 4] {
            assert!(
                matches!(state.lookup_get(0,0,5,ShapeId(id),7),Some(GetIcHit::Proto{holder,..}) if holder.0==id+1)
            );
            assert!(state.lookup_get(0, 0, 5, ShapeId(id), 8).is_none());
        }
    }
}
