#!/usr/bin/env bash
# Apalache inductive-invariant checks (MSW-108). The release archive is
# downloaded with a pinned checksum and is never committed.
#
# For each model, the script runs three queries:
#   init        Init => IndInv
#   consecution IndInv /\ Next => IndInv'
#   vacuity     IndInit has a state (a violation of FALSE is required)
# Then it runs the mutation set: each mutation breaks one guard or lemma and
# requires the consecution query to report the named invariant.
#
# Usage: scripts/formal/apalache.sh [pr|nightly]
# The PR run uses the roster bound in each module. The nightly run widens the
# claim roster bound from 3 to 4 names. APALACHE_JOBS sets the parallel
# queries (default 4, the CI runner size).
set -euo pipefail
cd "$(dirname "$0")/../.."
MODE="${1:-pr}"
JOBS="${APALACHE_JOBS:-4}"

APALACHE_VERSION="0.63.0"
# The versioned asset name. The GitHub API reports the same digest for it.
APALACHE_URL="https://github.com/apalache-mc/apalache/releases/download/v${APALACHE_VERSION}/apalache-${APALACHE_VERSION}.tgz"
APALACHE_SHA256="a756e96af249bf33cd7629667a49472cb26ac8227c48583da139b414834d59df"
APALACHE_DIR="target/apalache/apalache-${APALACHE_VERSION}"
STAMP="target/apalache/sha256"

mkdir -p target/apalache
if [ ! -x "$APALACHE_DIR/bin/apalache-mc" ] || [ "$(cat "$STAMP" 2>/dev/null)" != "$APALACHE_SHA256" ]; then
  echo "downloading Apalache ${APALACHE_VERSION}"
  rm -rf "$APALACHE_DIR" "$STAMP"
  archive="target/apalache/apalache.tgz"
  curl -fsSL -o "$archive" "$APALACHE_URL"
  echo "${APALACHE_SHA256}  ${archive}" | sha256sum -c -
  tar -xzf "$archive" -C target/apalache
  rm -f "$archive"
  echo "$APALACHE_SHA256" >"$STAMP"
fi
APALACHE="$PWD/$APALACHE_DIR/bin/apalache-mc"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
# The checked copy of specs/tla. Nightly widens the claim roster bound.
BASE="$WORK/base"
mkdir -p "$BASE"
cp specs/tla/*.tla "$BASE/"
if [ "$MODE" = "nightly" ]; then
  sed -i 's/^Universe == {"u1", "u2", "u3"}$/Universe == {"u1", "u2", "u3", "u4"}/' \
    "$BASE/SwapClaimInductive.tla"
  grep -q '^Universe == {"u1", "u2", "u3", "u4"}$' "$BASE/SwapClaimInductive.tla"
fi

# query <dir> <module> <init> <inv> <length> <log>: prints the Apalache exit
# code. 0 is no error, 12 is an invariant violation, others are tool errors.
query() {
  local dir="$1" module="$2" init="$3" inv="$4" length="$5" log="$6"
  local filter=()
  # At length 1, check the invariant only in the successor state.
  if [ "$length" -eq 1 ]; then
    filter=(--tuning-options='search.invariantFilter=1->.*')
  fi
  local status=0
  # Each query gets its own output directory: parallel runs that share one
  # can collide on the timestamped run folder.
  local out
  out="$(mktemp -d -p "$WORK")"
  (cd "$dir" && "$APALACHE" check --out-dir="$out" --cinit=ConstInit "${filter[@]}" \
    --init="$init" --next=Next --inv="$inv" --length="$length" "$module") \
    >"$log" 2>&1 || status=$?
  echo "$status"
}

# expect <label> <wanted-status> <dir> <module> <init> <inv> <length>
expect() {
  local label="$1" want="$2"
  shift 2
  local log
  log="$(mktemp -p "$WORK")"
  local got
  got="$(query "$@" "$log")"
  if [ "$got" != "$want" ]; then
    echo "FAIL: $label (Apalache exit $got, wanted $want)"
    tail -40 "$log"
    return 1
  fi
  echo "ok: $label"
}

# mutate <label> <invariant> <source> <module> <old> <new>
# Copies the base to a new directory, replaces one fragment in the source,
# and requires the consecution query to violate the named invariant.
mutate() {
  local label="$1" expected="$2" source="$3" module="$4" old="$5" new="$6"
  local dir
  dir="$(mktemp -d -p "$WORK")"
  cp "$BASE"/*.tla "$dir/"
  python3 - "$old" "$new" "$dir/$source" <<'PY' || return 1
import pathlib
import sys

old, new, path = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
text = path.read_text()
if old not in text:
    raise SystemExit(f"mutation pattern not found: {old}")
path.write_text(text.replace(old, new, 1))
PY
  expect "mutation detected: $label ($expected)" 12 "$dir" "$module" IndInit "$expected" 1
}

# Run the jobs with at most $JOBS in parallel, then print each result in
# order. Every job must pass.
declare -a JOB_OUT=()
declare -a JOB_PID=()
spawn() {
  while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do
    wait -n || true
  done
  local out
  out="$(mktemp -p "$WORK")"
  "$@" >"$out" 2>&1 &
  JOB_PID+=("$!")
  JOB_OUT+=("$out")
}

proofs() {
  local module="$1"
  spawn expect "$module init: Init => IndInv" 0 "$BASE" "$module" Init IndInv 0
  spawn expect "$module consecution: IndInv /\\ Next => IndInv'" 0 "$BASE" "$module" IndInit IndInv 1
  spawn expect "$module vacuity: IndInit has a state" 12 "$BASE" "$module" IndInit IndInitEmpty 0
}

echo "Apalache ${APALACHE_VERSION} inductive checks (${MODE}, ${JOBS} jobs)"
proofs SwapClaimInductive.tla
spawn mutate "offer allows own track" NoOwnOffer SwapClaim.tla SwapClaimInductive.tla \
  '/\ p /= Owner[t]' '/\ TRUE'
spawn mutate "offer ignores the expiry ban" NoExpiredReoffer SwapClaim.tla SwapClaimInductive.tla \
  '/\ <<t, p>> \notin banned' '/\ TRUE'
spawn mutate "offer ignores the holder guard" AtMostOneActivePerPerson SwapClaim.tla SwapClaimInductive.tla \
  '/\ \A other \in Tracks : holder[other] /= p' '/\ TRUE'
spawn mutate "offer allows two people for one track" AtMostOneOfferPerTrack SwapClaim.tla SwapClaimInductive.tla \
  '/\ \A other \in Participants : phase[t][other] /= "offered"' '/\ TRUE'
spawn mutate "offer allows two tracks for one person" AtMostOneOfferPerPerson SwapClaim.tla SwapClaimInductive.tla \
  '/\ \A other \in Tracks : phase[other][p] /= "offered"' '/\ TRUE'
spawn mutate "submit returns a seen pair to idle" NoRepeat SwapClaim.tla SwapClaimInductive.tla \
  'Submit(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ Clock <= due[t][p]
    /\ phase'"'"' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]' \
  'Submit(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ Clock <= due[t][p]
    /\ phase'"'"' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "idle"]]'
spawn mutate "claim skips the offer guard" NoOwnTrack SwapClaim.tla SwapClaimInductive.tla \
  'Claim(t, p) ==
    /\ phase[t][p] = "offered"' \
  'Claim(t, p) ==
    /\ TRUE'

proofs SwapDeliveryInductive.tla
spawn mutate "a retry ignores the nonce" NoDuplicateDelivery SwapDelivery.tla SwapDeliveryInductive.tla \
  "IF delivered[e] > 0 THEN delivered[e] ELSE delivered[e] + 1" "delivered[e] + 1"
spawn mutate "failure drops the host alert" FailedWereAlerted SwapDelivery.tla SwapDeliveryInductive.tla \
  "alerted' = alerted \\cup {e}" "UNCHANGED alerted"
spawn mutate "a crash drops the in-flight rows" NoLostEffect SwapDelivery.tla SwapDeliveryInductive.tla \
  "pending' = pending \\* SQLite keeps every row across a crash." "pending' = pending \\ inflight"
spawn mutate "ack an unsent effect" AckedWereSent SwapDelivery.tla SwapDeliveryInductive.tla \
  '/\ e \in inflight
    /\ e \in pending
    /\ pending'"'"' = pending \ {e}' \
  '/\ TRUE
    /\ e \in pending
    /\ pending'"'"' = pending \ {e}'
spawn mutate "enqueue allows a duplicate key" UniqueKeys SwapDelivery.tla SwapDeliveryInductive.tla \
  '/\ \A other \in enqueued : Key[other] /= Key[e]' '/\ TRUE'
spawn mutate "the in-flight lemma is dropped" IndInv SwapDeliveryInductive.tla SwapDeliveryInductive.tla \
  '    /\ InflightWasSent
' ''
spawn mutate "the pending lemma is dropped" IndInv SwapDeliveryInductive.tla SwapDeliveryInductive.tla \
  '    /\ PendingNotTerminal
' ''

failed=0
for i in "${!JOB_PID[@]}"; do
  wait "${JOB_PID[$i]}" || failed=1
  cat "${JOB_OUT[$i]}"
done
if [ "$failed" -ne 0 ]; then
  echo "Apalache: a check failed" >&2
  exit 1
fi
echo "Apalache: every inductive check and mutation passed"
