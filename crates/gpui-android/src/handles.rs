//! Handles Kotlin holds for Rust objects: an index and a generation packed in a `jlong`, never a
//! pointer. A released or forged handle fails the generation check and resolves to nothing.

pub(crate) struct HandleSlab<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

impl<T> Default for HandleSlab<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> HandleSlab<T> {
    /// Stores `value` and returns its handle, which is never zero: Kotlin uses 0 for "none".
    pub(crate) fn insert(&mut self, value: T) -> i64 {
        let index = match self.free.pop() {
            Some(index) => {
                let slot = &mut self.slots[index as usize];
                slot.value = Some(value);
                index
            }
            None => {
                self.slots.push(Slot {
                    generation: 1,
                    value: Some(value),
                });
                (self.slots.len() - 1) as u32
            }
        };
        pack(index, self.slots[index as usize].generation)
    }

    pub(crate) fn get(&self, handle: i64) -> Option<&T> {
        let (index, generation) = unpack(handle)?;
        let slot = self.slots.get(index as usize)?;
        (slot.generation == generation)
            .then_some(slot.value.as_ref())
            .flatten()
    }

    /// Every stored value, in no particular order.
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots.iter().filter_map(|slot| slot.value.as_ref())
    }

    /// Takes the value out; the handle and every copy of it stop resolving.
    pub(crate) fn remove(&mut self, handle: i64) -> Option<T> {
        let (index, generation) = unpack(handle)?;
        let slot = self.slots.get_mut(index as usize)?;
        if slot.generation != generation {
            return None;
        }
        let value = slot.value.take()?;
        // Generation 0 is never handed out, so a wrapped counter still never matches 0.
        slot.generation = slot.generation.checked_add(1).unwrap_or(1);
        self.free.push(index);
        Some(value)
    }
}

fn pack(index: u32, generation: u32) -> i64 {
    ((u64::from(generation) << 32) | u64::from(index)) as i64
}

fn unpack(handle: i64) -> Option<(u32, u32)> {
    let raw = handle as u64;
    let generation = (raw >> 32) as u32;
    (generation != 0).then_some((raw as u32, generation))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserted_value_resolves_by_its_handle() {
        let mut slab = HandleSlab::default();
        let handle = slab.insert("activity");
        assert_eq!(slab.get(handle), Some(&"activity"));
    }

    #[test]
    fn handles_are_never_zero() {
        let mut slab = HandleSlab::default();
        assert_ne!(slab.insert(()), 0);
    }

    #[test]
    fn removed_handle_no_longer_resolves() {
        let mut slab = HandleSlab::default();
        let handle = slab.insert(1);
        slab.remove(handle);
        assert_eq!(slab.get(handle), None);
    }

    #[test]
    fn stale_handle_does_not_resolve_to_a_reused_slot() {
        let mut slab = HandleSlab::default();
        let stale = slab.insert(1);
        slab.remove(stale);
        let fresh = slab.insert(2);
        assert_eq!((slab.get(stale), slab.get(fresh)), (None, Some(&2)));
    }

    #[test]
    fn forged_handle_does_not_resolve() {
        let mut slab = HandleSlab::default();
        slab.insert(1);
        assert_eq!(slab.get(0x7fff_0000_0000_0000), None);
    }

    #[test]
    fn removing_twice_returns_nothing_the_second_time() {
        let mut slab = HandleSlab::default();
        let handle = slab.insert(1);
        assert_eq!((slab.remove(handle), slab.remove(handle)), (Some(1), None));
    }
}
