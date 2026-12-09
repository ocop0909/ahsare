//! Thread-safe atomic dispatch table supporting live zero-downtime hot-patching.

use std::collections::HashMap;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, RwLock};

/// Thread-safe function dispatch table backed by [`AtomicPtr`] slots.
///
/// Readers invoke compiled functions via acquire-loads without holding the map
/// lock across the call, while live upgrades atomically swap the target pointer
/// via [`AtomicDispatchTable::hot_patch`].
#[derive(Debug, Default)]
pub struct AtomicDispatchTable {
    slots: RwLock<HashMap<String, Arc<AtomicPtr<u8>>>>,
}

impl AtomicDispatchTable {
    /// Creates an empty [`AtomicDispatchTable`].
    pub fn new() -> Self {
        Self {
            slots: RwLock::new(HashMap::new()),
        }
    }

    /// Registers a named dispatch slot pointing to `ptr`.
    ///
    /// If `slot` already exists, its atomic pointer is updated in place.
    pub fn register(&self, slot: &str, ptr: *const u8) {
        if let Some(existing) = self
            .slots
            .read()
            .expect("dispatch table lock poisoned")
            .get(slot)
            .cloned()
        {
            existing.store(ptr.cast_mut(), Ordering::Release);
            return;
        }

        let mut guard = self.slots.write().expect("dispatch table lock poisoned");
        guard
            .entry(slot.to_string())
            .and_modify(|entry| entry.store(ptr.cast_mut(), Ordering::Release))
            .or_insert_with(|| Arc::new(AtomicPtr::new(ptr.cast_mut())));
    }

    /// Atomically replaces the function pointer stored in `slot` with `new_ptr`.
    ///
    /// If `slot` has not been registered yet, it is created with `new_ptr`.
    pub fn hot_patch(&self, slot: &str, new_ptr: *const u8) {
        if let Some(existing) = self
            .slots
            .read()
            .expect("dispatch table lock poisoned")
            .get(slot)
            .cloned()
        {
            existing.store(new_ptr.cast_mut(), Ordering::Release);
            return;
        }

        let mut guard = self.slots.write().expect("dispatch table lock poisoned");
        guard
            .entry(slot.to_string())
            .and_modify(|entry| entry.store(new_ptr.cast_mut(), Ordering::Release))
            .or_insert_with(|| Arc::new(AtomicPtr::new(new_ptr.cast_mut())));
    }

    /// Invokes a 2-argument `(i64, i64) -> i64` function registered under `slot`.
    ///
    /// Returns `None` if `slot` is not registered or stores a null pointer.
    pub fn call_i64_i64(&self, slot: &str, a: i64, b: i64) -> Option<i64> {
        let entry = self
            .slots
            .read()
            .expect("dispatch table lock poisoned")
            .get(slot)
            .cloned()?;

        let raw_ptr = entry.load(Ordering::Acquire);
        if raw_ptr.is_null() {
            return None;
        }

        // SAFETY: Callers must register valid compiled `extern "C" fn(i64, i64) -> i64`
        // pointers whose underlying JIT memory remains alive for the lifetime of calls.
        let func: extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(raw_ptr) };
        Some(func(a, b))
    }
}
