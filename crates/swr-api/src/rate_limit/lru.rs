// SPDX-License-Identifier: GPL-3.0-or-later

//! A map of fixed capacity that forgets the least recently used entry to make room
//! (`docs/security/rate-limiting.md#bounded-state`).
//!
//! The nodes live in one vector allocated at creation and are linked in use order; the index is a
//! hash map reserved for twice the capacity. Neither grows after creation, so a flood of distinct
//! keys replaces entries instead of adding memory. Every operation is constant time.

use std::collections::HashMap;
use std::hash::Hash;

const NIL: usize = usize::MAX;

#[derive(Debug)]
struct Node<K, V> {
    key: K,
    value: V,
    prev: usize,
    next: usize,
}

/// The map; `capacity` is at least 1.
#[derive(Debug)]
pub(crate) struct Lru<K, V> {
    index: HashMap<K, usize>,
    nodes: Vec<Node<K, V>>,
    free: Vec<usize>,
    head: usize,
    tail: usize,
    capacity: usize,
}

impl<K: Copy + Eq + Hash, V> Lru<K, V> {
    /// An empty map that holds at most `capacity` entries (at least 1).
    pub(crate) fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            // Twice the entries: replacing keys leaves deleted marks in the table, and with at most
            // half of it in use they are cleared in place instead of growing it.
            index: HashMap::with_capacity(capacity.saturating_mul(2)),
            nodes: Vec::with_capacity(capacity),
            free: Vec::new(),
            head: NIL,
            tail: NIL,
            capacity,
        }
    }

    /// Entries held now.
    pub(crate) fn len(&self) -> usize {
        self.index.len()
    }

    /// The most entries the map holds.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// The value of `key`, made the most recently used; `None` when absent.
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let slot = *self.index.get(key)?;
        self.touch(slot);
        Some(&mut self.nodes[slot].value)
    }

    /// The value of `key`, inserted with `make` when absent (forgetting the least recently used
    /// entry when the map is full), made the most recently used. The flag says whether an entry
    /// was forgotten to make room.
    pub(crate) fn entry(&mut self, key: K, make: impl FnOnce() -> V) -> (&mut V, bool) {
        if let Some(&slot) = self.index.get(&key) {
            self.touch(slot);
            return (&mut self.nodes[slot].value, false);
        }
        let mut evicted = false;
        let slot = if let Some(slot) = self.free.pop() {
            self.nodes[slot].key = key;
            self.nodes[slot].value = make();
            slot
        } else if self.nodes.len() < self.capacity {
            self.nodes.push(Node {
                key,
                value: make(),
                prev: NIL,
                next: NIL,
            });
            self.nodes.len() - 1
        } else {
            let slot = self.tail;
            self.unlink(slot);
            let old = self.nodes[slot].key;
            self.index.remove(&old);
            self.nodes[slot].key = key;
            self.nodes[slot].value = make();
            evicted = true;
            slot
        };
        self.index.insert(key, slot);
        self.push_front(slot);
        (&mut self.nodes[slot].value, evicted)
    }

    /// Removes `key`; its value, if it was present.
    pub(crate) fn remove(&mut self, key: &K) -> Option<&V> {
        let slot = self.index.remove(key)?;
        self.unlink(slot);
        self.free.push(slot);
        Some(&self.nodes[slot].value)
    }

    fn touch(&mut self, slot: usize) {
        if self.head != slot {
            self.unlink(slot);
            self.push_front(slot);
        }
    }

    fn unlink(&mut self, slot: usize) {
        let (prev, next) = (self.nodes[slot].prev, self.nodes[slot].next);
        if prev == NIL {
            self.head = next;
        } else {
            self.nodes[prev].next = next;
        }
        if next == NIL {
            self.tail = prev;
        } else {
            self.nodes[next].prev = prev;
        }
        self.nodes[slot].prev = NIL;
        self.nodes[slot].next = NIL;
    }

    fn push_front(&mut self, slot: usize) {
        self.nodes[slot].prev = NIL;
        self.nodes[slot].next = self.head;
        if self.head != NIL {
            self.nodes[self.head].prev = slot;
        }
        self.head = slot;
        if self.tail == NIL {
            self.tail = slot;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_used_entry_is_forgotten() {
        let mut map = Lru::new(3);
        for key in 0..3 {
            let (_, evicted) = map.entry(key, || key * 10);
            assert!(!evicted);
        }
        // 0 is used again: 1 is now the oldest.
        assert_eq!(map.get_mut(&0), Some(&mut 0));
        let (value, evicted) = map.entry(3, || 30);
        assert_eq!((*value, evicted), (30, true));
        assert!(map.get_mut(&1).is_none());
        assert_eq!(map.len(), 3);
        assert_eq!(map.get_mut(&0), Some(&mut 0));
        assert_eq!(map.get_mut(&2), Some(&mut 20));
    }

    #[test]
    fn a_removed_slot_is_reused_without_forgetting() {
        let mut map = Lru::new(2);
        map.entry(1, || 1);
        map.entry(2, || 2);
        assert_eq!(map.remove(&1), Some(&1));
        assert!(map.remove(&1).is_none());
        let (_, evicted) = map.entry(3, || 3);
        assert!(!evicted);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get_mut(&2), Some(&mut 2));
    }

    #[test]
    fn many_distinct_keys_never_grow_the_storage() {
        let mut map = Lru::new(64);
        let (index, nodes) = (map.index.capacity(), map.nodes.capacity());
        for key in 0..100_000_u64 {
            map.entry(key, || key);
        }
        assert_eq!(map.len(), 64);
        assert_eq!(map.capacity(), 64);
        // Deleted marks lower the free room the index reports, but it never grows past its first
        // allocation.
        assert!(map.index.capacity() <= index, "the index never grows");
        assert_eq!(map.nodes.capacity(), nodes, "the nodes never reallocate");
        // The newest 64 keys remain.
        assert!(map.get_mut(&99_999).is_some());
        assert!(map.get_mut(&99_936).is_some());
        assert!(map.get_mut(&99_935).is_none());
    }
}
