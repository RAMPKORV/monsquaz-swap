#!/usr/bin/env bash
# Loom: exhaustive interleavings for the inbound queue registry (MSW-135).
#
# The product type (`QueueRegistry`) selects the Loom `Mutex` and `AtomicBool`
# under `--cfg loom`, so the test instruments the same code that ships. Loom
# cannot run Tokio tasks or SQLite, so the outbox, the sent ledger, and the
# Notify wakeups stay with `specs/tla/SwapDelivery.tla` and the DB tests.
#
# Requirements: the standard toolchain. Loom is a dev-dependency.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== loom: inbound queue registry =="
RUSTFLAGS="${RUSTFLAGS:-} --cfg loom" \
  cargo test -p swap-engine --test loom_queues --release

echo "== loom OK =="
