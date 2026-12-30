//! Nivel de ejecución adaptativo T1 (`ADR-0020`, `ADR-0075`, especificación v4.0 §§10–11).
//!
//! Mantiene tablas laterales mutables por instancia con reserva tardía (`0 B`
//! en reposo hasta la primera grabación de IC), slots compactos `<= 48 B` en
//! layout SoA, tabla lateral `proto_poly` para el 3.º y 4.º receptor de
//! prototipo, estado `Megamorphic` anti-thrashing, crecimiento por ocupación o
//! colisiones acotado por `ic_budget_bytes` y contadores de diagnóstico opt-in.
//! El bytecode `.nbc` sigue siendo 100% inmutable y compartible.
//! `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;
use core::mem::size_of;
use negu_runtime::{ObjectHandle, ShapeId};

/// Presupuesto por defecto de tablas laterales T1 por contexto (256 KiB).
pub const DEFAULT_IC_BUDGET_BYTES: usize = 256 * 1024;
const POLY_CAP: usize = 4;
const PROTO_INLINE_CAP: usize = 2;
const INITIAL_IC_SLOTS: usize = 16;
const PROBE_LEN: usize = 4;

/// Nivel de ejecución seleccionado para un `VmContext`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionTier {
    /// Intérprete puro de referencia (oráculo diferencial).
    T0,
    /// Intérprete con inline caches laterales y especializaciones reversibles.
    #[default]
    T1,
}

/// Estadísticas de uso, crecimiento y aciertos de las tablas laterales T1 (`G1`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tier1Stats {
    pub ic_table_bytes: usize,
    pub ic_budget_bytes: usize,
    pub peak_ic_table_bytes: usize,
    pub fn_calls_bytes: usize,
    pub occupied_slots: usize,
    pub growth_events: u32,
    pub get_hits: u64,
    pub get_misses: u64,
    pub set_hits: u64,
    pub set_misses: u64,
    pub proto_hits: u64,
    pub megamorphic_sites: u32,
}

#[derive(Debug, Default)]
struct Tier1Counters {
    get_hits: Cell<u64>,
    get_misses: Cell<u64>,
    set_hits: Cell<u64>,
    set_misses: Cell<u64>,
    proto_hits: Cell<u64>,
}

impl Tier1Counters {
    #[cold]
    #[inline(never)]
    fn record_get(&self, enabled: bool, hit: Option<GetIcHit>) {
        if !enabled {
            return;
        }
        match hit {
            Some(GetIcHit::Own(_)) => self.get_hits.set(self.get_hits.get().saturating_add(1)),
            Some(GetIcHit::Proto { .. }) => {
                self.get_hits.set(self.get_hits.get().saturating_add(1));
                self.proto_hits.set(self.proto_hits.get().saturating_add(1));
            }
            None => self.get_misses.set(self.get_misses.get().saturating_add(1)),
        }
    }

    #[cold]
    #[inline(never)]
    fn record_set(&self, enabled: bool, hit: bool) {
        if !enabled {
            return;
        }
        if hit {
            self.set_hits.set(self.set_hits.get().saturating_add(1));
        } else {
            self.set_misses.set(self.set_misses.get().saturating_add(1));
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ProtoPolyEntry {
    epoch: u64,
    shapes: [u32; POLY_CAP],
    holders: [u32; POLY_CAP],
    holder_shapes: [u32; POLY_CAP],
    slots: [u16; POLY_CAP],
    len: u8,
}

#[derive(Clone, Copy, Debug)]
pub enum PropIcKind {
    Empty,
    GetOwn {
        dict_epoch: u64,
        shapes: [u32; POLY_CAP],
        slots: [u16; POLY_CAP],
        len: u8,
    },
    GetProto {
        epoch: u64,
        shapes: [u32; PROTO_INLINE_CAP],
        holders: [u32; PROTO_INLINE_CAP],
        holder_shapes: [u32; PROTO_INLINE_CAP],
        slots: [u16; PROTO_INLINE_CAP],
        len: u8,
    },
    GetProtoPoly {
        idx: u32,
    },
    SetOwn {
        dict_epoch: u64,
        shapes: [u32; POLY_CAP],
        slots: [u16; POLY_CAP],
        len: u8,
    },
    SetTransition {
        epoch: u64,
        from_shape: u32,
        to_shape: u32,
        slot: u16,
    },
    Megamorphic,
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

/// Estado lateral T1 por instancia de `VmContext` (reserva tardía: `0 B` en reposo).
#[derive(Debug)]
pub struct Tier1State {
    enabled: bool,
    ic_budget_bytes: usize,
    max_cap: usize,
    mask: usize,
    slots: Vec<PropIcSlot>,
    proto_poly: Vec<ProtoPolyEntry>,
    occupied_slots: usize,
    collisions: u32,
    peak_ic_table_bytes: usize,
    growth_events: u32,
    megamorphic_sites: u32,
    counters: Option<Box<Tier1Counters>>,
    fn_calls: Vec<Vec<u32>>,
    loop_hits: u64,
}

impl Tier1State {
    pub fn new(tier: ExecutionTier, ic_budget_bytes: usize) -> Self {
        let enabled = tier == ExecutionTier::T1;
        let slot_size = size_of::<PropIcSlot>().max(1);
        let max_slots = if enabled {
            ic_budget_bytes / slot_size
        } else {
            0
        };
        let max_cap = if max_slots == 0 {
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
            max_cap,
            mask: 0,
            slots: Vec::new(),
            proto_poly: Vec::new(),
            occupied_slots: 0,
            collisions: 0,
            peak_ic_table_bytes: 0,
            growth_events: 0,
            megamorphic_sites: 0,
            counters: None,
            fn_calls: Vec::new(),
            loop_hits: 0,
        }
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    #[inline]
    pub fn has_ic_capacity(&self) -> bool {
        self.enabled && self.max_cap > 0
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
        self.slots
            .len()
            .saturating_mul(size_of::<PropIcSlot>())
            .saturating_add(
                self.proto_poly
                    .len()
                    .saturating_mul(size_of::<ProtoPolyEntry>()),
            )
    }

    pub fn counters_enabled(&self) -> bool {
        self.counters.is_some()
    }

    pub fn set_counters_enabled(&mut self, enabled: bool) {
        if enabled {
            if self.counters.is_none() {
                self.counters = Some(Box::default());
            }
        } else {
            self.counters = None;
        }
    }

    pub fn stats(&self) -> Tier1Stats {
        let fn_calls_bytes: usize = self
            .fn_calls
            .iter()
            .map(|v| v.capacity() * size_of::<u32>())
            .sum();
        let (get_hits, get_misses, set_hits, set_misses, proto_hits) =
            if let Some(c) = self.counters.as_deref() {
                (
                    c.get_hits.get(),
                    c.get_misses.get(),
                    c.set_hits.get(),
                    c.set_misses.get(),
                    c.proto_hits.get(),
                )
            } else {
                (0, 0, 0, 0, 0)
            };
        Tier1Stats {
            ic_table_bytes: self.ic_table_bytes(),
            ic_budget_bytes: self.ic_budget_bytes,
            peak_ic_table_bytes: self.peak_ic_table_bytes,
            fn_calls_bytes,
            occupied_slots: self.occupied_slots,
            growth_events: self.growth_events,
            get_hits,
            get_misses,
            set_hits,
            set_misses,
            proto_hits,
            megamorphic_sites: self.megamorphic_sites,
        }
    }

    #[inline]
    pub fn loop_hits(&self) -> u64 {
        self.loop_hits
    }

    #[inline]
    pub fn record_back_edge(&mut self) {
        if self.enabled && self.counters.is_some() {
            self.loop_hits = self.loop_hits.wrapping_add(1);
        }
    }

    fn ensure_table_for_write(&mut self) -> bool {
        if !self.enabled || self.max_cap == 0 {
            return false;
        }
        let slot_size = size_of::<PropIcSlot>();
        if self.slots.is_empty() {
            let init_cap = INITIAL_IC_SLOTS.min(self.max_cap);
            let mut table = Vec::new();
            if table.try_reserve_exact(init_cap).is_err() {
                return false;
            }
            table.resize(init_cap, PropIcSlot::EMPTY);
            self.slots = table;
            self.mask = init_cap - 1;
            self.occupied_slots = 0;
            self.collisions = 0;
            self.peak_ic_table_bytes = self.peak_ic_table_bytes.max(init_cap * slot_size);
            self.growth_events = self.growth_events.saturating_add(1);
            return true;
        }
        let cap = self.slots.len();
        let high_load = self.occupied_slots.saturating_mul(2) >= cap;
        let high_collisions = self.collisions >= 256;
        if (high_load || high_collisions) && cap < self.max_cap {
            let new_cap = cap.saturating_mul(2).min(self.max_cap);
            let mut table = Vec::new();
            if table.try_reserve_exact(new_cap).is_ok() {
                table.resize(new_cap, PropIcSlot::EMPTY);
                let poly_bytes = self
                    .proto_poly
                    .len()
                    .saturating_mul(size_of::<ProtoPolyEntry>());
                self.peak_ic_table_bytes = self.peak_ic_table_bytes.max(
                    (cap + new_cap)
                        .saturating_mul(slot_size)
                        .saturating_add(poly_bytes),
                );
                self.slots = table;
                self.proto_poly.clear();
                self.mask = new_cap - 1;
                self.occupied_slots = 0;
                self.collisions = 0;
                self.megamorphic_sites = 0;
                self.growth_events = self.growth_events.saturating_add(1);
            }
        }
        true
    }

    pub fn register_module(&mut self, fn_count: usize) {
        if self.enabled && self.counters.is_some() {
            self.fn_calls.push(vec![0u32; fn_count]);
        }
    }

    pub fn register_or_reuse_module(&mut self, mod_id: u32, fn_count: usize) {
        if !self.enabled || self.counters.is_none() {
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
                if matches!(slot.kind, PropIcKind::Megamorphic) {
                    self.megamorphic_sites = self.megamorphic_sites.saturating_sub(1);
                }
                *slot = PropIcSlot::EMPTY;
                self.occupied_slots = self.occupied_slots.saturating_sub(1);
            }
        }
        if self.occupied_slots == 0 {
            self.proto_poly.clear();
            self.collisions = 0;
        }
    }

    #[inline]
    pub fn record_call(&mut self, mod_id: u32, fn_idx: u32) {
        if self.enabled && self.counters.is_some() {
            self.record_call_slow(mod_id, fn_idx);
        }
    }

    #[cold]
    #[inline(never)]
    fn record_call_slow(&mut self, mod_id: u32, fn_idx: u32) {
        let m = mod_id as usize;
        let f = fn_idx as usize;
        if m >= self.fn_calls.len() {
            self.fn_calls.resize_with(m + 1, Vec::new);
        }
        let fns = &mut self.fn_calls[m];
        if f >= fns.len() {
            fns.resize(f + 1, 0);
        }
        fns[f] = fns[f].saturating_add(1);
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

    #[cold]
    #[inline(never)]
    fn lookup_get_proto_poly(
        &self,
        idx: u32,
        recv_shape: ShapeId,
        proto_epoch: u64,
    ) -> Option<GetIcHit> {
        let entry = self.proto_poly.get(idx as usize)?;
        if entry.epoch != proto_epoch {
            return None;
        }
        let n = entry.len as usize;
        for i in 0..n {
            if entry.shapes[i] == recv_shape.0 {
                return Some(GetIcHit::Proto {
                    holder: ObjectHandle(entry.holders[i]),
                    holder_shape: ShapeId(entry.holder_shapes[i]),
                    slot: entry.slots[i] as usize,
                });
            }
        }
        None
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    #[cfg_attr(debug_assertions, inline)]
    fn find_slot_read(&self, h: usize, tag: u64) -> Option<usize> {
        let idx0 = h & self.mask;
        let t0 = self.slots[idx0].tag;
        if t0 == tag {
            return Some(idx0);
        }
        if t0 == 0 {
            return None;
        }
        self.find_slot_read_probe(h, tag)
    }

    #[cold]
    #[inline(never)]
    fn find_slot_read_probe(&self, h: usize, tag: u64) -> Option<usize> {
        for step in 1..PROBE_LEN {
            let idx = (h + step) & self.mask;
            let t = self.slots[idx].tag;
            if t == tag {
                return Some(idx);
            }
            if t == 0 {
                return None;
            }
        }
        None
    }

    #[cold]
    #[inline(never)]
    fn lookup_get_own_poly(
        shapes: &[u32; POLY_CAP],
        slots: &[u16; POLY_CAP],
        len: u8,
        recv_shape: ShapeId,
    ) -> Option<GetIcHit> {
        let n = (len as usize).min(POLY_CAP);
        for i in 1..n {
            if shapes[i] == recv_shape.0 {
                return Some(GetIcHit::Own(slots[i] as usize));
            }
        }
        None
    }

    #[cold]
    #[inline(never)]
    fn lookup_get_proto_inline_poly(
        shapes: &[u32; PROTO_INLINE_CAP],
        holders: &[u32; PROTO_INLINE_CAP],
        holder_shapes: &[u32; PROTO_INLINE_CAP],
        slots: &[u16; PROTO_INLINE_CAP],
        len: u8,
        recv_shape: ShapeId,
    ) -> Option<GetIcHit> {
        let n = (len as usize).min(PROTO_INLINE_CAP);
        for i in 1..n {
            if shapes[i] == recv_shape.0 {
                return Some(GetIcHit::Proto {
                    holder: ObjectHandle(holders[i]),
                    holder_shape: ShapeId(holder_shapes[i]),
                    slot: slots[i] as usize,
                });
            }
        }
        None
    }

    #[cold]
    #[inline(never)]
    fn lookup_set_own_poly(
        shapes: &[u32; POLY_CAP],
        slots: &[u16; POLY_CAP],
        len: u8,
        recv_shape: ShapeId,
    ) -> Option<SetIcHit> {
        let n = (len as usize).min(POLY_CAP);
        for i in 1..n {
            if shapes[i] == recv_shape.0 {
                return Some(SetIcHit::Own(slots[i] as usize));
            }
        }
        None
    }

    #[inline]
    fn find_slot_write(&mut self, h: usize, tag: u64) -> usize {
        let mut first_empty = None;
        for step in 0..PROBE_LEN {
            let idx = (h + step) & self.mask;
            let t = self.slots[idx].tag;
            if t == tag {
                return idx;
            }
            if t == 0 && first_empty.is_none() {
                first_empty = Some(idx);
            }
        }
        if let Some(empty) = first_empty {
            return empty;
        }
        self.collisions = self.collisions.saturating_add(1);
        h & self.mask
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    #[cfg_attr(debug_assertions, inline)]
    fn lookup_get_inner(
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
        let idx = self.find_slot_read(h, tag)?;
        let slot = &self.slots[idx];
        match &slot.kind {
            PropIcKind::GetOwn {
                dict_epoch,
                shapes,
                slots,
                len,
            } if *dict_epoch == 0 || *dict_epoch == proto_epoch => {
                if *len > 0 && shapes[0] == recv_shape.0 {
                    return Some(GetIcHit::Own(slots[0] as usize));
                }
                if *len > 1 {
                    return Self::lookup_get_own_poly(shapes, slots, *len, recv_shape);
                }
                None
            }
            PropIcKind::GetProto {
                epoch,
                shapes,
                holders,
                holder_shapes,
                slots,
                len,
            } if *epoch == proto_epoch => {
                if *len > 0 && shapes[0] == recv_shape.0 {
                    return Some(GetIcHit::Proto {
                        holder: ObjectHandle(holders[0]),
                        holder_shape: ShapeId(holder_shapes[0]),
                        slot: slots[0] as usize,
                    });
                }
                if *len > 1 {
                    return Self::lookup_get_proto_inline_poly(
                        shapes,
                        holders,
                        holder_shapes,
                        slots,
                        *len,
                        recv_shape,
                    );
                }
                None
            }
            PropIcKind::GetProtoPoly { idx } => {
                self.lookup_get_proto_poly(*idx, recv_shape, proto_epoch)
            }
            _ => None,
        }
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    #[cfg_attr(debug_assertions, inline)]
    pub fn lookup_get(
        &self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        recv_shape: ShapeId,
        proto_epoch: u64,
    ) -> Option<GetIcHit> {
        let hit = self.lookup_get_inner(mod_id, fn_idx, pc, recv_shape, proto_epoch);
        if let Some(c) = self.counters.as_deref() {
            c.record_get(self.enabled, hit);
        }
        hit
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
        if !self.ensure_table_for_write() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let idx = self.find_slot_write(h, tag);
        let entry = &mut self.slots[idx];
        if entry.tag == 0 {
            self.occupied_slots += 1;
        } else if entry.tag == tag {
            match &mut entry.kind {
                PropIcKind::Megamorphic => return,
                PropIcKind::GetOwn {
                    dict_epoch: old,
                    shapes,
                    slots,
                    len,
                } if *old == dict_epoch => {
                    for &sh in &shapes[..*len as usize] {
                        if sh == shape.0 {
                            return;
                        }
                    }
                    if (*len as usize) < POLY_CAP {
                        let i = *len as usize;
                        shapes[i] = shape.0;
                        slots[i] = slot;
                        *len += 1;
                    } else {
                        entry.kind = PropIcKind::Megamorphic;
                        self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                    }
                    return;
                }
                PropIcKind::GetProto { epoch, .. } if *epoch == dict_epoch => {
                    entry.kind = PropIcKind::Megamorphic;
                    self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                    return;
                }
                PropIcKind::GetProtoPoly { idx: poly_idx } => {
                    let poly_idx = *poly_idx as usize;
                    if self
                        .proto_poly
                        .get(poly_idx)
                        .is_some_and(|e| e.epoch == dict_epoch)
                    {
                        self.slots[idx].kind = PropIcKind::Megamorphic;
                        self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                        return;
                    }
                }
                _ => {}
            }
        }
        let mut shapes = [0u32; POLY_CAP];
        let mut slots = [0u16; POLY_CAP];
        shapes[0] = shape.0;
        slots[0] = slot;
        self.slots[idx] = PropIcSlot {
            tag,
            kind: PropIcKind::GetOwn {
                dict_epoch,
                shapes,
                slots,
                len: 1,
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
        if !self.ensure_table_for_write() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let idx = self.find_slot_write(h, tag);
        let existing_tag = self.slots[idx].tag;
        if existing_tag == 0 {
            self.occupied_slots += 1;
        } else if existing_tag == tag {
            match self.slots[idx].kind {
                PropIcKind::Megamorphic => return,
                PropIcKind::GetProto {
                    epoch: prev,
                    mut shapes,
                    mut holders,
                    mut holder_shapes,
                    mut slots,
                    mut len,
                } if prev == epoch => {
                    for i in 0..len as usize {
                        if shapes[i] == recv_shape.0 {
                            holders[i] = holder.0;
                            holder_shapes[i] = holder_shape.0;
                            slots[i] = slot;
                            self.slots[idx].kind = PropIcKind::GetProto {
                                epoch,
                                shapes,
                                holders,
                                holder_shapes,
                                slots,
                                len,
                            };
                            return;
                        }
                    }
                    if (len as usize) < PROTO_INLINE_CAP {
                        let i = len as usize;
                        shapes[i] = recv_shape.0;
                        holders[i] = holder.0;
                        holder_shapes[i] = holder_shape.0;
                        slots[i] = slot;
                        len += 1;
                        self.slots[idx].kind = PropIcKind::GetProto {
                            epoch,
                            shapes,
                            holders,
                            holder_shapes,
                            slots,
                            len,
                        };
                        return;
                    }
                    let next_bytes = self
                        .ic_table_bytes()
                        .saturating_add(size_of::<ProtoPolyEntry>());
                    let poly_idx = u32::try_from(self.proto_poly.len()).ok();
                    if next_bytes <= self.ic_budget_bytes
                        && let Some(poly_idx) = poly_idx
                        && self.proto_poly.try_reserve(1).is_ok()
                    {
                        let mut p_shapes = [0u32; POLY_CAP];
                        let mut p_holders = [0u32; POLY_CAP];
                        let mut p_hshapes = [0u32; POLY_CAP];
                        let mut p_slots = [0u16; POLY_CAP];
                        p_shapes[..PROTO_INLINE_CAP].copy_from_slice(&shapes);
                        p_holders[..PROTO_INLINE_CAP].copy_from_slice(&holders);
                        p_hshapes[..PROTO_INLINE_CAP].copy_from_slice(&holder_shapes);
                        p_slots[..PROTO_INLINE_CAP].copy_from_slice(&slots);
                        p_shapes[PROTO_INLINE_CAP] = recv_shape.0;
                        p_holders[PROTO_INLINE_CAP] = holder.0;
                        p_hshapes[PROTO_INLINE_CAP] = holder_shape.0;
                        p_slots[PROTO_INLINE_CAP] = slot;
                        self.proto_poly.push(ProtoPolyEntry {
                            epoch,
                            shapes: p_shapes,
                            holders: p_holders,
                            holder_shapes: p_hshapes,
                            slots: p_slots,
                            len: (PROTO_INLINE_CAP + 1) as u8,
                        });
                        self.peak_ic_table_bytes =
                            self.peak_ic_table_bytes.max(self.ic_table_bytes());
                        self.slots[idx].kind = PropIcKind::GetProtoPoly { idx: poly_idx };
                    } else {
                        self.slots[idx].kind = PropIcKind::Megamorphic;
                        self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                    }
                    return;
                }
                PropIcKind::GetProtoPoly { idx: poly_idx } => {
                    if let Some(entry) = self.proto_poly.get_mut(poly_idx as usize) {
                        if entry.epoch == epoch {
                            for i in 0..entry.len as usize {
                                if entry.shapes[i] == recv_shape.0 {
                                    entry.holders[i] = holder.0;
                                    entry.holder_shapes[i] = holder_shape.0;
                                    entry.slots[i] = slot;
                                    return;
                                }
                            }
                            if (entry.len as usize) < POLY_CAP {
                                let i = entry.len as usize;
                                entry.shapes[i] = recv_shape.0;
                                entry.holders[i] = holder.0;
                                entry.holder_shapes[i] = holder_shape.0;
                                entry.slots[i] = slot;
                                entry.len += 1;
                            } else {
                                self.slots[idx].kind = PropIcKind::Megamorphic;
                                self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                            }
                            return;
                        }
                        // Época distinta: reutilizamos la entrada lateral sin filtrar capacidad.
                        entry.epoch = epoch;
                        entry.shapes[0] = recv_shape.0;
                        entry.holders[0] = holder.0;
                        entry.holder_shapes[0] = holder_shape.0;
                        entry.slots[0] = slot;
                        entry.len = 1;
                        return;
                    }
                }
                PropIcKind::GetOwn { dict_epoch, .. } if dict_epoch == epoch => {
                    self.slots[idx].kind = PropIcKind::Megamorphic;
                    self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                    return;
                }
                _ => {}
            }
        }
        let mut shapes = [0u32; PROTO_INLINE_CAP];
        let mut holders = [0u32; PROTO_INLINE_CAP];
        let mut holder_shapes = [0u32; PROTO_INLINE_CAP];
        let mut slots = [0u16; PROTO_INLINE_CAP];
        shapes[0] = recv_shape.0;
        holders[0] = holder.0;
        holder_shapes[0] = holder_shape.0;
        slots[0] = slot;
        self.slots[idx] = PropIcSlot {
            tag,
            kind: PropIcKind::GetProto {
                epoch,
                shapes,
                holders,
                holder_shapes,
                slots,
                len: 1,
            },
        };
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    #[cfg_attr(debug_assertions, inline)]
    fn lookup_set_inner(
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
        let idx = self.find_slot_read(h, tag)?;
        let slot = &self.slots[idx];
        match &slot.kind {
            PropIcKind::SetOwn {
                dict_epoch,
                shapes,
                slots,
                len,
            } if *dict_epoch == 0 || *dict_epoch == proto_epoch => {
                if *len > 0 && shapes[0] == recv_shape.0 {
                    return Some(SetIcHit::Own(slots[0] as usize));
                }
                if *len > 1 {
                    return Self::lookup_set_own_poly(shapes, slots, *len, recv_shape);
                }
                None
            }
            PropIcKind::SetTransition {
                epoch,
                from_shape,
                to_shape,
                slot,
            } if *epoch == proto_epoch && *from_shape == recv_shape.0 => {
                Some(SetIcHit::Transition {
                    to_shape: ShapeId(*to_shape),
                    slot: *slot as usize,
                })
            }
            _ => None,
        }
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    #[cfg_attr(debug_assertions, inline)]
    pub fn lookup_set(
        &self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        recv_shape: ShapeId,
        proto_epoch: u64,
    ) -> Option<SetIcHit> {
        let hit = self.lookup_set_inner(mod_id, fn_idx, pc, recv_shape, proto_epoch);
        if let Some(c) = self.counters.as_deref() {
            c.record_set(self.enabled, hit.is_some());
        }
        hit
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
        if !self.ensure_table_for_write() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let idx = self.find_slot_write(h, tag);
        let entry = &mut self.slots[idx];
        if entry.tag == 0 {
            self.occupied_slots += 1;
        } else if entry.tag == tag {
            match &mut entry.kind {
                PropIcKind::Megamorphic => return,
                PropIcKind::SetOwn {
                    dict_epoch: old,
                    shapes,
                    slots,
                    len,
                } if *old == dict_epoch => {
                    for &sh in &shapes[..*len as usize] {
                        if sh == shape.0 {
                            return;
                        }
                    }
                    if (*len as usize) < POLY_CAP {
                        let i = *len as usize;
                        shapes[i] = shape.0;
                        slots[i] = slot;
                        *len += 1;
                    } else {
                        entry.kind = PropIcKind::Megamorphic;
                        self.megamorphic_sites = self.megamorphic_sites.saturating_add(1);
                    }
                    return;
                }
                _ => {}
            }
        }
        let mut shapes = [0u32; POLY_CAP];
        let mut slots = [0u16; POLY_CAP];
        shapes[0] = shape.0;
        slots[0] = slot;
        self.slots[idx] = PropIcSlot {
            tag,
            kind: PropIcKind::SetOwn {
                dict_epoch,
                shapes,
                slots,
                len: 1,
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
        if !self.ensure_table_for_write() {
            return;
        }
        let (h, tag) = Self::site_key(mod_id, fn_idx, pc);
        let idx = self.find_slot_write(h, tag);
        if self.slots[idx].tag == 0 {
            self.occupied_slots += 1;
        } else if self.slots[idx].tag == tag
            && matches!(self.slots[idx].kind, PropIcKind::Megamorphic)
        {
            return;
        }
        self.slots[idx] = PropIcSlot {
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
    fn slot_stays_compact() {
        assert!(size_of::<PropIcSlot>() <= 48);
    }

    #[test]
    fn four_prototype_receivers_share_a_site_then_go_megamorphic() {
        let mut state = Tier1State::new(ExecutionTier::T1, DEFAULT_IC_BUDGET_BYTES);
        state.set_counters_enabled(true);
        assert_eq!(state.ic_table_bytes(), 0);
        for id in [2, 4, 6, 8] {
            state.record_get_proto(
                0,
                0,
                5,
                ShapeId(id),
                ObjectHandle(id + 1),
                ShapeId(10),
                1,
                7,
            );
        }
        assert!(state.ic_table_bytes() > 0 && state.ic_table_bytes() <= DEFAULT_IC_BUDGET_BYTES);
        assert_eq!(state.proto_poly.len(), 1);
        for id in [2, 4, 6, 8] {
            assert!(matches!(
                state.lookup_get(0, 0, 5, ShapeId(id), 7),
                Some(GetIcHit::Proto { holder, .. }) if holder.0 == id + 1
            ));
            assert!(state.lookup_get(0, 0, 5, ShapeId(id), 8).is_none());
        }
        // El 5.º receptor promueve el sitio a `Megamorphic`.
        state.record_get_proto(0, 0, 5, ShapeId(12), ObjectHandle(13), ShapeId(10), 1, 7);
        assert_eq!(state.stats().megamorphic_sites, 1);
        assert!(state.lookup_get(0, 0, 5, ShapeId(2), 7).is_none());
        assert!(state.stats().get_hits >= 4 && state.stats().proto_hits >= 4);
    }

    #[test]
    fn grows_lazily_without_exceeding_budget_and_handles_collisions() {
        let zero = Tier1State::new(ExecutionTier::T1, 0);
        assert!(!zero.has_ic_capacity());

        let budget = 16 * 1024;
        let mut state = Tier1State::new(ExecutionTier::T1, budget);
        assert!(state.has_ic_capacity());
        assert_eq!(state.ic_table_bytes(), 0);
        for pc in 0..100usize {
            state.record_get_own(0, 0, pc, ShapeId(1), 0, 0);
        }
        let st = state.stats();
        assert!(st.ic_table_bytes > 0 && st.ic_table_bytes <= budget);
        assert!(st.growth_events >= 1);

        // Colisiones de 2 sitios coexisten gracias al sondeo lineal de 4 slots.
        let mut coex = Tier1State::new(ExecutionTier::T1, budget);
        coex.record_get_own(0, 0, 0, ShapeId(1), 7, 0);
        let init_cap = coex.slots.len();
        assert_eq!(init_cap, 16);
        assert_eq!(coex.stats().occupied_slots, 1);
        let target_bucket = Tier1State::site_key(0, 0, 0).0 & (init_cap - 1);
        let mut seen = Vec::new();
        for pc in 1..20_000usize {
            let (h, _) = Tier1State::site_key(0, 0, pc);
            if (h & (init_cap - 1)) == target_bucket {
                seen.push(pc);
                if seen.len() == 5 {
                    break;
                }
            }
        }
        assert_eq!(seen.len(), 5);
        coex.record_get_own(0, 0, seen[0], ShapeId(2), 9, 0);
        assert!(matches!(
            coex.lookup_get(0, 0, 0, ShapeId(1), 0),
            Some(GetIcHit::Own(7))
        ));
        assert!(matches!(
            coex.lookup_get(0, 0, seen[0], ShapeId(2), 0),
            Some(GetIcHit::Own(9))
        ));
        assert_eq!(coex.collisions, 0);

        // Más de 4 colisiones en el mismo cubo disparan crecimiento acotado.
        let mut colliding = Tier1State::new(ExecutionTier::T1, budget);
        colliding.record_get_own(0, 0, 0, ShapeId(1), 0, 0);
        for i in 0..1_500 {
            let pc = match i % 5 {
                0 => 0,
                k => seen[k - 1],
            };
            colliding.record_get_own(0, 0, pc, ShapeId(1), 0, 0);
        }
        assert!(
            colliding.slots.len() > init_cap,
            "expected collision-driven resize"
        );
        assert!(colliding.ic_table_bytes() <= budget);
    }
}
