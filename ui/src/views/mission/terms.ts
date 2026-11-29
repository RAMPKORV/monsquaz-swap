// One name for the handoff cycle. Classic events count rounds (R01 is the
// seed round); async events count waves. Copy must never mix the two.
import type { EventSummary } from "../../types";

export type EventMode = EventSummary["mode"];

/** A zero-based assignment index in the event's own language. */
export function cycleLabel(mode: EventMode, index: number): string {
  return mode === "Async"
    ? `Wave ${index + 1}`
    : `R${String(index + 2).padStart(2, "0")}`;
}

/** A one-based cycle number, for a sentence that already names the cycle. */
export function cycleNumber(mode: EventMode, index: number): number {
  return mode === "Async" ? index + 1 : index + 2;
}
