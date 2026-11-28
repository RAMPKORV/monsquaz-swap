//! Per-participant inbound queue registry.
//!
//! The registry owns the stopped flag and the queue map under one lock. A
//! registration either inserts before `stop` drains the map, or it sees the
//! stopped flag. Therefore no queue appears after `stop` returns. The Loom test
//! in `tests/loom_queues.rs` instruments this type.
//!
//! `tests/loom_queues.rs` builds the crate with `--cfg loom`, so the type uses
//! the Loom `Mutex` and `AtomicBool` in that build. The product build uses the
//! standard library types. The code is the same.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(loom)]
use loom::sync::atomic::{AtomicBool, Ordering};
#[cfg(loom)]
use loom::sync::{Mutex, MutexGuard};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(loom))]
use std::sync::{Mutex, MutexGuard};

#[derive(Debug)]
struct Inner<K, V> {
    stopped: AtomicBool,
    entries: Mutex<HashMap<K, V>>,
}

#[derive(Debug)]
pub struct QueueRegistry<K, V> {
    inner: Arc<Inner<K, V>>,
}

impl<K, V> Clone for QueueRegistry<K, V> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<K, V> Default for QueueRegistry<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> QueueRegistry<K, V> {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                stopped: AtomicBool::new(false),
                entries: Mutex::new(HashMap::new()),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<K, V>> {
        self.inner
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(any(test, loom))]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    #[cfg(any(test, loom))]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<K, V> QueueRegistry<K, V>
where
    K: Eq + std::hash::Hash,
{
    /// Run `use_value` on the value for a key, or insert the value from `make`
    /// first. Returns `None` when the registry is stopped. Both closures run
    /// while the lock is held, so two callers can never create two values for
    /// one key and no caller sees a value after `stop` begins to drain.
    pub fn with_entry<R>(
        &self,
        key: K,
        make: impl FnOnce() -> V,
        use_value: impl FnOnce(&V) -> R,
    ) -> Option<R> {
        let mut entries = self.lock();
        if self.inner.stopped.load(Ordering::SeqCst) {
            return None;
        }
        let value = entries.entry(key).or_insert_with(make);
        Some(use_value(value))
    }

    /// Refuse new registrations and return every registered value. The map is
    /// empty when this function returns.
    pub fn stop(&self) -> Vec<V> {
        self.inner.stopped.store(true, Ordering::SeqCst);
        let mut entries = self.lock();
        entries.drain().map(|(_, value)| value).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registered_value_is_returned_once() {
        let registry: QueueRegistry<u32, u32> = QueueRegistry::new();
        assert_eq!(registry.with_entry(1, || 10, |value| *value), Some(10));
        assert_eq!(registry.with_entry(1, || 20, |value| *value), Some(10));
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn a_stop_drains_and_refuses_new_values() {
        let registry: QueueRegistry<u32, u32> = QueueRegistry::new();
        registry.with_entry(1, || 10, |_| ());
        registry.with_entry(2, || 20, |_| ());
        let mut stopped = registry.stop();
        stopped.sort_unstable();
        assert_eq!(stopped, vec![10, 20]);
        assert!(registry.is_empty());
        assert_eq!(registry.with_entry(3, || 30, |value| *value), None);
        assert!(registry.is_empty());
    }
}
