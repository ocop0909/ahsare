//! The local names of one running function body, view or script block, and the hasher used
//! for the interpreter's name tables.
//!
//! A loop body runs millions of times, and each pass opens a block, binds a name or two and
//! reads a handful. Local names are therefore kept in one flat list that borrows each name
//! from the program being run: opening a block records a position, binding a name appends a
//! pair, closing the block cuts the list back, and reading a name compares it with the few
//! names in sight. Nothing is allocated and nothing is hashed per pass.

use crate::value::Value;
use std::hash::{BuildHasherDefault, Hasher};

struct Slot<'a> {
    name: &'a str,
    value: Value,
}

/// Frames of local names, innermost last. `'a` is the program text the names come from.
pub(crate) struct Scopes<'a> {
    slots: Vec<Slot<'a>>,
    /// Number of open frames.
    depth: usize,
    /// Where each of the first [`NEAR_FRAMES`] open frames starts in `slots`. Few bodies nest
    /// blocks deeper, so a call needs no second list.
    near: [usize; NEAR_FRAMES],
    /// Where the frames beyond those start.
    far: Vec<usize>,
    /// What the caller gets back for a lent parameter that the function gave a new value
    /// (see `effects.rs`): the value the parameter held just before, kept once.
    detached: Vec<Slot<'a>>,
}

const NEAR_FRAMES: usize = 6;

impl<'a> Scopes<'a> {
    /// No frame at all: the script's own statements, whose names live in the interpreter.
    pub(crate) const fn new() -> Self {
        Self {
            slots: Vec::new(),
            depth: 0,
            near: [0; NEAR_FRAMES],
            far: Vec::new(),
            detached: Vec::new(),
        }
    }

    /// One empty frame.
    pub(crate) fn with_frame() -> Self {
        Self::for_call(0)
    }

    /// One empty frame with room for `names` names and a few more before the list has to
    /// grow.
    pub(crate) fn for_call(names: usize) -> Self {
        let mut scopes = Self::new();
        scopes.slots.reserve_exact(names + 4);
        scopes.push_frame();
        scopes
    }

    /// Number of open frames.
    #[inline]
    pub(crate) fn depth(&self) -> usize {
        self.depth
    }

    #[inline]
    pub(crate) fn push_frame(&mut self) {
        let start = self.slots.len();
        match self.near.get_mut(self.depth) {
            Some(mark) => *mark = start,
            None => self.far.push(start),
        }
        self.depth += 1;
    }

    /// Closes the innermost frame and forgets its names.
    #[inline]
    pub(crate) fn pop_frame(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        let start = match self.near.get(self.depth) {
            Some(mark) => *mark,
            None => self.far.pop().unwrap_or(0),
        };
        self.slots.truncate(start);
    }

    /// Closes frames until `depth` of them are open.
    pub(crate) fn truncate(&mut self, depth: usize) {
        while self.depth > depth {
            self.pop_frame();
        }
    }

    /// Where the innermost frame starts; no frame may be missing.
    #[inline]
    fn start(&self) -> usize {
        match self.near.get(self.depth - 1) {
            Some(mark) => *mark,
            None => self.far.last().copied().unwrap_or(0),
        }
    }

    /// Binds `name` in the innermost frame, replacing a binding of the same name there.
    /// Does nothing when no frame is open.
    #[inline]
    pub(crate) fn bind(&mut self, name: &'a str, value: Value) {
        if self.depth == 0 {
            return;
        }
        let start = self.start();
        for slot in &mut self.slots[start..] {
            if slot.name == name {
                slot.value = value;
                return;
            }
        }
        self.slots.push(Slot { name, value });
    }

    /// The innermost binding of `name`.
    #[inline]
    pub(crate) fn get(&self, name: &str) -> Option<&Value> {
        self.slots
            .iter()
            .rev()
            .find(|slot| slot.name == name)
            .map(|slot| &slot.value)
    }

    /// The innermost binding of `name`, to change it.
    #[inline]
    pub(crate) fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.slots
            .iter_mut()
            .rev()
            .find(|slot| slot.name == name)
            .map(|slot| &mut slot.value)
    }

    #[inline]
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Where the outermost frame (a function's parameters and top-level locals) ends.
    fn first_frame_end(&self) -> usize {
        if self.depth >= 2 {
            self.near[1]
        } else {
            self.slots.len()
        }
    }

    /// `true` when a frame inside the outermost one binds `name`.
    pub(crate) fn bound_above_first(&self, name: &str) -> bool {
        let end = self.first_frame_end();
        self.slots[end..].iter().any(|slot| slot.name == name)
    }

    /// Keeps the value `name` holds in the outermost frame for the caller, unless one is
    /// already kept or the outermost frame does not bind `name`.
    pub(crate) fn detach(&mut self, name: &'a str) {
        if self.depth == 0 || self.detached.iter().any(|slot| slot.name == name) {
            return;
        }
        let end = self.first_frame_end();
        if let Some(slot) = self.slots[..end].iter().find(|slot| slot.name == name) {
            let value = slot.value.clone();
            self.detached.push(Slot { name, value });
        }
    }

    /// Takes what [`Self::detach`] kept for `name`, else what the outermost frame binds to it.
    pub(crate) fn take_lent(&mut self, name: &str) -> Option<Value> {
        if let Some(pos) = self.detached.iter().position(|slot| slot.name == name) {
            return Some(self.detached.swap_remove(pos).value);
        }
        if self.depth == 0 {
            return None;
        }
        let end = self.first_frame_end();
        self.slots[..end]
            .iter_mut()
            .find(|slot| slot.name == name)
            .map(|slot| std::mem::replace(&mut slot.value, Value::Unit))
    }
}

/// Hasher for tables keyed by names of the program (functions, script-level names). The keys
/// come from the program's own text, so the flood resistance of the standard hasher buys
/// nothing here, and it costs more than the rest of a name lookup together.
#[derive(Default, Clone, Copy)]
pub(crate) struct NameHasher(u64);

const NAME_HASH_SEED: u64 = 0x517c_c1b7_2722_0a95;

impl NameHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(NAME_HASH_SEED);
    }
}

impl Hasher for NameHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let mut word = [0u8; 8];
            word.copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut word = [0u8; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(word));
        }
    }

    #[inline]
    fn write_u8(&mut self, byte: u8) {
        self.add(u64::from(byte));
    }

    #[inline]
    fn finish(&self) -> u64 {
        // The table takes its bucket from the low bits and its tag from the high ones; the
        // multiplication above mixes upwards only, so fold the high half down.
        self.0 ^ (self.0 >> 32)
    }
}

pub(crate) type NameMap<V> = std::collections::HashMap<String, V, BuildHasherDefault<NameHasher>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_shadow_and_close() {
        let mut scopes = Scopes::with_frame();
        scopes.bind("x", Value::Int(1));
        scopes.push_frame();
        scopes.bind("x", Value::Int(2));
        scopes.bind("y", Value::Int(3));
        assert!(matches!(scopes.get("x"), Some(Value::Int(2))));
        assert!(scopes.bound_above_first("x"));
        scopes.bind("x", Value::Int(4));
        assert!(matches!(scopes.get("x"), Some(Value::Int(4))));
        scopes.pop_frame();
        assert!(matches!(scopes.get("x"), Some(Value::Int(1))));
        assert!(scopes.get("y").is_none());
        assert!(!scopes.bound_above_first("x"));
        assert_eq!(scopes.depth(), 1);
    }

    #[test]
    fn truncate_closes_every_frame_above() {
        let mut scopes = Scopes::with_frame();
        scopes.bind("a", Value::Int(1));
        scopes.push_frame();
        scopes.bind("b", Value::Int(2));
        scopes.push_frame();
        scopes.bind("c", Value::Int(3));
        scopes.truncate(1);
        assert_eq!(scopes.depth(), 1);
        assert!(scopes.contains("a") && !scopes.contains("b") && !scopes.contains("c"));
        scopes.truncate(5);
        assert_eq!(scopes.depth(), 1);
    }

    #[test]
    fn frames_reopen_after_closing() {
        let mut scopes = Scopes::new();
        for round in 0..3 {
            scopes.push_frame();
            scopes.bind("i", Value::Int(round));
            scopes.push_frame();
            scopes.bind("j", Value::Int(round + 10));
            assert!(matches!(scopes.get("i"), Some(Value::Int(n)) if *n == round));
            assert!(scopes.bound_above_first("j") && !scopes.bound_above_first("i"));
            scopes.pop_frame();
            assert!(!scopes.contains("j"));
            scopes.pop_frame();
            assert_eq!(scopes.depth(), 0);
            assert!(!scopes.contains("i"));
        }
        scopes.pop_frame();
        assert_eq!(scopes.depth(), 0);
    }

    #[test]
    fn deep_nesting_keeps_every_frame() {
        let names: Vec<String> = (0..20).map(|i| format!("v{i}")).collect();
        let mut scopes = Scopes::with_frame();
        for (i, name) in names.iter().enumerate() {
            scopes.push_frame();
            scopes.bind(name, Value::Int(i as i64));
            scopes.bind("same", Value::Int(i as i64));
        }
        assert_eq!(scopes.depth(), 21);
        for i in (0..20).rev() {
            assert!(matches!(scopes.get("same"), Some(Value::Int(n)) if *n == i));
            assert!(scopes.contains(&names[i as usize]));
            scopes.pop_frame();
            assert!(!scopes.contains(&names[i as usize]));
        }
        assert_eq!(scopes.depth(), 1);
        assert!(!scopes.contains("same"));
    }

    #[test]
    fn no_frame_binds_nothing() {
        let mut scopes = Scopes::new();
        scopes.bind("x", Value::Int(1));
        assert!(scopes.get("x").is_none());
        scopes.detach("x");
        assert!(scopes.take_lent("x").is_none());
    }

    #[test]
    fn a_lent_value_is_kept_once() {
        let mut scopes = Scopes::for_call(1);
        scopes.bind("xs", Value::Int(1));
        scopes.push_frame();
        scopes.detach("xs");
        *scopes.get_mut("xs").expect("bound") = Value::Int(2);
        scopes.detach("xs");
        scopes.pop_frame();
        assert!(matches!(scopes.take_lent("xs"), Some(Value::Int(1))));
        assert!(matches!(scopes.take_lent("xs"), Some(Value::Int(2))));
        assert!(scopes.take_lent("other").is_none());
    }

    #[test]
    fn name_map_finds_its_keys() {
        let mut map: NameMap<usize> = NameMap::default();
        for i in 0..2000 {
            map.insert(format!("name_{i}"), i);
            map.insert("x".repeat(i % 40 + 1) + &i.to_string(), i);
        }
        for i in 0..2000 {
            assert_eq!(map.get(format!("name_{i}").as_str()), Some(&i));
        }
        assert!(!map.contains_key("name_2000"));
    }
}
