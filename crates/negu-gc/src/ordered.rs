//! Almacenamiento en orden de inserción para Map y Set (ADR-0109).

extern crate alloc;
use crate::GcError;
use alloc::vec::Vec;
use negu_runtime::Value;

const END: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
struct Link {
    hash: u32,
    next: u32,
}

/// Para enteros o handles de objetos consecutivos el propio desplazamiento
/// identifica la entrada. Las claves mixtas usan cadenas de índices de 32 bits.
#[derive(Clone, Default, Debug)]
pub struct OrderedCollection {
    entries: Vec<(Value, Value)>,
    links: Vec<Link>,
    heads: Vec<u32>,
    // Solo el prefijo que sobrevivió a una compactación necesita números
    // explícitos. El resto ocupa un intervalo consecutivo que termina en next.
    serials: Vec<u64>,
    next: u64,
    live: usize,
    first: i32,
    objects: bool,
}

#[inline]
pub fn integer_hash(i: i32) -> u32 {
    let h = (i as u32).wrapping_mul(0x9e37_79b1);
    h ^ (h >> 16)
}

impl OrderedCollection {
    #[inline]
    fn ordinal(&self, key: Value) -> Option<i32> {
        if self.objects {
            key.as_object().map(|h| h.0 as i32)
        } else {
            key.as_int32()
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.live
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = &(Value, Value)> {
        self.entries.iter().filter(|(k, _)| !k.is_hole())
    }
    pub fn byte_len(&self) -> usize {
        self.entries.capacity() * size_of::<(Value, Value)>()
            + self.links.capacity() * size_of::<Link>()
            + self.heads.capacity() * size_of::<u32>()
            + self.serials.capacity() * size_of::<u64>()
    }

    #[inline]
    pub fn find<E>(
        &self,
        key: Value,
        hash: u32,
        mut equal: impl FnMut(Value) -> Result<bool, E>,
    ) -> Result<Option<(usize, Value)>, E> {
        if self.heads.is_empty() {
            let Some(i) = self.ordinal(key) else {
                return Ok(None);
            };
            let pos = i.wrapping_sub(self.first) as u32 as usize;
            return Ok(self
                .entries
                .get(pos)
                .filter(|(k, _)| !k.is_hole())
                .map(|&(_, v)| (pos, v)));
        }
        let mut idx = self.heads[hash as usize & (self.heads.len() - 1)];
        while idx != END {
            let pos = idx as usize;
            let link = self.links[pos];
            if link.hash == hash {
                let (k, v) = self.entries[pos];
                if k.raw_bits() == key.raw_bits() || equal(k)? {
                    return Ok(Some((pos, v)));
                }
            }
            idx = link.next;
        }
        Ok(None)
    }

    // El cursor es el número de inserción, no el índice físico. Una compactación
    // conserva esos números sin retener ni recorrer los iteradores activos.
    pub fn next_from(&self, cursor: u64) -> Option<(u64, Value, Value)> {
        let base = self.next - self.entries.len() as u64;
        let start = if cursor < base + self.serials.len() as u64 {
            self.serials.partition_point(|&id| id < cursor)
        } else {
            (cursor - base).min(self.entries.len() as u64) as usize
        };
        self.entries[start..]
            .iter()
            .enumerate()
            .find_map(|(i, &(k, v))| {
                if k.is_hole() {
                    return None;
                }
                let pos = start + i;
                let id = self.serials.get(pos).copied().unwrap_or(base + pos as u64);
                Some((id + 1, k, v))
            })
    }

    #[inline]
    fn stays_dense(&self, key: Value) -> bool {
        if self.entries.is_empty() {
            return key.is_int32() || key.is_object();
        }
        self.heads.is_empty()
            && self
                .ordinal(key)
                .is_some_and(|i| i as i64 == self.first as i64 + self.entries.len() as i64)
    }

    #[inline]
    pub fn has_room(&self, key: Value) -> bool {
        self.entries.len() < self.entries.capacity()
            && (!self.heads.is_empty() || self.stays_dense(key))
    }

    fn layout_for_insert(&self, key: Value) -> Result<(usize, bool), GcError> {
        let cap = self.entries.capacity();
        let full = self.entries.len() == cap;
        // Con rotación de claves, compactar en vez de duplicar la reserva.
        let compact = full && cap > 0 && self.live <= cap - cap / 4;
        let dense = !compact && self.stays_dense(key);
        let target = if full && !compact {
            cap.checked_mul(2).ok_or(GcError::OutOfMemory)?.max(4)
        } else {
            cap
        };
        if target > u32::MAX as usize {
            return Err(GcError::OutOfMemory);
        }
        Ok((target, dense))
    }

    pub fn growth(&self, key: Value) -> Result<usize, GcError> {
        let (target, dense) = self.layout_for_insert(key)?;
        let mut bytes = 0usize;
        for (slots, stride) in [
            (
                target.saturating_sub(self.entries.capacity()),
                size_of::<(Value, Value)>(),
            ),
            (
                if dense {
                    0
                } else {
                    target.saturating_sub(self.links.capacity())
                },
                size_of::<Link>(),
            ),
            (
                if dense {
                    0
                } else {
                    target.saturating_sub(self.heads.capacity())
                },
                size_of::<u32>(),
            ),
            (
                if dense || self.live == self.entries.len() {
                    0
                } else {
                    target.saturating_sub(self.serials.capacity())
                },
                size_of::<u64>(),
            ),
        ] {
            bytes = bytes
                .checked_add(slots.checked_mul(stride).ok_or(GcError::OutOfMemory)?)
                .ok_or(GcError::OutOfMemory)?;
        }
        Ok(bytes)
    }

    pub fn reserve(&mut self, key: Value) -> Result<(), GcError> {
        let (target, dense) = self.layout_for_insert(key)?;
        let compact = self.live != self.entries.len() && !dense;
        if compact {
            self.serials
                .try_reserve_exact(target - self.serials.len())
                .map_err(|_| GcError::OutOfMemory)?;
        }
        if !dense {
            self.links
                .try_reserve_exact(target - self.links.len())
                .map_err(|_| GcError::OutOfMemory)?;
            self.heads
                .try_reserve_exact(target - self.heads.len())
                .map_err(|_| GcError::OutOfMemory)?;
        }
        self.entries
            .try_reserve_exact(target - self.entries.len())
            .map_err(|_| GcError::OutOfMemory)?;
        if dense {
            return Ok(());
        }
        let was_dense = self.heads.is_empty();
        self.heads.resize(target, END);
        self.heads.fill(END);
        let base = self.next - self.entries.len() as u64;
        let mut dest = 0;
        for src in 0..self.entries.len() {
            if self.entries[src].0.is_hole() {
                continue;
            }
            if compact {
                let serial = self.serials.get(src).copied().unwrap_or(base + src as u64);
                if dest < self.serials.len() {
                    self.serials[dest] = serial;
                } else {
                    self.serials.push(serial);
                }
            }
            let hash = if was_dense {
                integer_hash(self.first.wrapping_add(src as i32))
            } else {
                self.links[src].hash
            };
            let head = &mut self.heads[hash as usize & (target - 1)];
            let link = Link { hash, next: *head };
            *head = dest as u32;
            if was_dense {
                self.links.push(link);
            } else {
                self.links[dest] = link;
            }
            self.entries[dest] = self.entries[src];
            dest += 1;
        }
        self.serials.truncate(dest);
        self.entries.truncate(dest);
        self.links.truncate(dest);
        Ok(())
    }

    #[inline]
    pub fn append(&mut self, hash: u32, key: Value, value: Value) {
        debug_assert!(self.has_room(key));
        if self.heads.is_empty() {
            if self.entries.is_empty() {
                self.objects = key.is_object();
                self.first = self.ordinal(key).unwrap_or_default();
            }
        } else {
            let mask = self.heads.len() - 1;
            let head = &mut self.heads[hash as usize & mask];
            self.links.push(Link { hash, next: *head });
            *head = self.entries.len() as u32;
        }
        self.entries.push((key, value));
        self.next += 1;
        self.live += 1;
    }

    #[inline]
    pub fn update(&mut self, pos: usize, value: Value) {
        self.entries[pos].1 = value;
    }

    pub fn remove(&mut self, pos: usize) {
        if !self.heads.is_empty() {
            let link = self.links[pos];
            let mask = self.heads.len() - 1;
            let head = &mut self.heads[link.hash as usize & mask];
            if *head == pos as u32 {
                *head = link.next;
            } else {
                let mut prev = *head as usize;
                while self.links[prev].next != pos as u32 {
                    prev = self.links[prev].next as usize;
                }
                self.links[prev].next = link.next;
            }
        }
        self.entries[pos] = (Value::HOLE, Value::UNDEFINED);
        self.live -= 1;
        if self.live == 0 {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        *self = Self {
            next: self.next,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use negu_runtime::ObjectHandle;

    #[test]
    fn mixed_keys_compaction_and_collisions_preserve_order() {
        let mut c = OrderedCollection::default();
        let mut model = Vec::new();
        for i in 0..4000 {
            let key = if i < 20 {
                Value::from_object(ObjectHandle(i))
            } else {
                Value::from_int32(i as i32 - 20)
            };
            if !c.has_room(key) {
                let predicted = c.byte_len() + c.growth(key).unwrap();
                c.reserve(key).unwrap();
                assert_eq!(c.byte_len(), predicted);
            }
            // El handle y el entero del mismo ordinal comparten hash.
            c.append(integer_hash(key.raw_bits() as i32), key, key);
            model.push(key);
            if i >= 20 {
                let k = model.remove((i as usize * 17) % model.len());
                let n = k
                    .as_int32()
                    .unwrap_or_else(|| k.as_object().unwrap().0 as i32);
                let (pos, _) = c
                    .find(k, integer_hash(n), |_| Ok::<_, ()>(false))
                    .unwrap()
                    .unwrap();
                c.remove(pos);
            }
            if i % 50 == 0 {
                assert_eq!(c.len(), model.len());
                assert!(
                    c.iter()
                        .map(|p| p.0.raw_bits())
                        .eq(model.iter().map(|v| v.raw_bits()))
                );
                assert!(c.byte_len() < 4096);
            }
        }
    }
}
