//! Loom models of the inbound queue registry (MSW-135).
//!
//! Run with `scripts/loom.sh`. A normal `cargo test` compiles this file as an
//! empty test target because `cfg(loom)` is off.
//!
//! The model covers the single-writer registry: at most one queue per
//! participant, and no queue survives `stop`. The outbox and sent ledger are
//! durable SQLite rows with status-guarded updates; Loom cannot execute SQLite,
//! so `specs/tla/SwapDelivery.tla` and the DB tests cover them instead.

#![cfg(loom)]

use loom::sync::Arc;
use loom::thread;

use swap_engine::queues::QueueRegistry;

/// A registration that races a stop either lands before the drain or sees the
/// stopped flag. No queue remains after `stop` returns.
#[test]
fn a_stop_never_leaves_a_queue_behind() {
    loom::model(|| {
        let registry: Arc<QueueRegistry<u32, u32>> = Arc::new(QueueRegistry::new());
        let writer = registry.clone();
        let stopper = registry.clone();
        let writer = thread::spawn(move || {
            writer.with_entry(1, || 10, |value| *value);
        });
        let stopper = thread::spawn(move || {
            stopper.stop();
        });
        writer.join().unwrap();
        stopper.join().unwrap();
        assert_eq!(registry.len(), 0, "a queue survived the stop");
    });
}

/// Two writers that register the same participant see one queue and one value.
/// `make` must run at most once per key.
#[test]
fn two_writers_register_one_queue() {
    loom::model(|| {
        let registry: Arc<QueueRegistry<u32, u32>> = Arc::new(QueueRegistry::new());
        let first = registry.clone();
        let second = registry.clone();
        let first = thread::spawn(move || first.with_entry(1, || 10, |value| *value));
        let second = thread::spawn(move || second.with_entry(1, || 20, |value| *value));
        let first = first.join().unwrap();
        let second = second.join().unwrap();
        assert!(first.is_some(), "a writer must get a value");
        assert_eq!(first, second, "both writers must see the same queue");
        assert!(matches!(first, Some(10) | Some(20)));
        assert_eq!(registry.len(), 1, "one participant must have one queue");
    });
}

/// A stop and a registration on different keys do not lose a value: the caller
/// either gets the value back from `stop` or is refused.
#[test]
fn a_stop_drains_every_registered_value() {
    loom::model(|| {
        let registry: Arc<QueueRegistry<u32, u32>> = Arc::new(QueueRegistry::new());
        let writer = registry.clone();
        let stopper = registry.clone();
        let writer = thread::spawn(move || writer.with_entry(7, || 70, |value| *value));
        let stopper = thread::spawn(move || stopper.stop());
        let inserted = writer.join().unwrap();
        let drained = stopper.join().unwrap();
        let survived = if inserted.is_some() {
            drained.contains(&70)
        } else {
            !drained.contains(&70)
        };
        assert!(survived, "a registered value was lost");
        assert_eq!(registry.len(), 0);
    });
}
