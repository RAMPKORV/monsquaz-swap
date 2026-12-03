// One name for a track's place in its chain. Rounds events count rounds
// (Round 1 makes the first tracks, D-116); queue events count steps: step 1
// is the first edit after the seed. "Batch" names only the daily release
// (R2 S1). Copy must never mix the two.
import type { EventSummary } from "../../types";

export type EventMode = EventSummary["mode"];

/** A zero-based assignment index in the event's own language. */
export function cycleLabel(mode: EventMode, index: number): string {
  return mode === "Queue" ? `Step ${index + 1}` : `Round ${index + 2}`;
}

/** A one-based cycle number, for a sentence that already names the cycle. */
export function cycleNumber(mode: EventMode, index: number): number {
  return mode === "Queue" ? index + 1 : index + 2;
}
