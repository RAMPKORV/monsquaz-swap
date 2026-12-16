import { createContext, useContext } from "react";
import type { EventMode } from "./types";

/**
 * D-113/D-122: the host sees a track by its owner ("Mira's track"), never by
 * its code; "seed" names only the Round 1 file. The code stays in internal
 * data, exports, and logs. With names hidden for screen sharing, every owner
 * reads "a track" (D-124).
 */
export type TrackNames = {
  /** Track code to seed owner display name. */
  owners: Record<string, string>;
  /**
   * D-124: every person that the snapshot names, such as a holder, a late
   * seed, or a seed reviewer. Hide names masks these bare names too.
   */
  people?: string[];
  /** D-124: the event mode, so a queue turn reads "Step 2", not "Round 3". */
  mode?: EventMode;
  /** The host hid names for screen sharing. */
  hidden: boolean;
  /** Turn the screen-sharing mask on or off, for every view. */
  setHidden?: (hidden: boolean) => void;
};

export const TrackNamesContext = createContext<TrackNames>({ owners: {}, hidden: false });

/** "Mira's track", or "Jonas' track" for a name that ends in s (D-122). */
export function trackOf(owner: string): string {
  return `${possessive(owner)} track`;
}

/** "Mira's seed": only for the Round 1 file itself (D-115). */
export function seedOf(owner: string): string {
  return `${possessive(owner)} seed`;
}

function possessive(name: string): string {
  const trimmed = name.trim();
  return trimmed.endsWith("s") || trimmed.endsWith("S") ? `${trimmed}'` : `${trimmed}'s`;
}

/** The cycle of a one-based turn number: Round 3, or Step 1 in queue mode. */
export function cycleOf(mode: EventMode | undefined, round: number): string {
  return mode === "Queue" ? `Step ${Math.max(1, round - 1)}` : `Round ${round}`;
}

/**
 * The host label for one track: "Mira's track", or "Mira's track · Round 3"
 * where the cycle matters. Hidden names read "a track".
 */
export function trackName(names: TrackNames, code: string, round?: number | null): string {
  const owner = names.owners[code];
  const base = names.hidden || !owner ? "a track" : trackOf(owner);
  return round != null ? `${base} · ${cycleOf(names.mode, round)}` : base;
}

/** The label at the start of a sentence. */
export function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function escaped(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Both possessive spellings: the engine's "James' track" and an older "James's track". */
function maskTrackWords(text: string, person: string): string {
  let out = text;
  for (const phrase of [trackOf(person), seedOf(person), `${person}'s track`, `${person}'s seed`]) {
    out = out.split(phrase).join("a track");
  }
  return out;
}

/**
 * Mask server copy for screen sharing. Each "Mira's track" (or an engine
 * line's "Mira's seed") becomes "a track", and each bare person name becomes
 * "a person" (D-124). A sentence that starts with one keeps its capital.
 */
export function maskNames(names: TrackNames, text: string): string {
  if (!names.hidden) {
    return text;
  }
  const people = [...new Set([...Object.values(names.owners), ...(names.people ?? [])])]
    .filter(Boolean)
    .sort((left, right) => right.length - left.length);
  let out = text;
  for (const person of people) {
    out = maskTrackWords(out, person);
  }
  for (const person of people) {
    // A name is a word, not a fragment of a longer name or word. The Unicode
    // boundary keeps "Åsa" whole and never masks the "Al" inside "Alan".
    const pattern = new RegExp(`(?<![\\p{L}\\p{N}_])${escaped(person)}(?![\\p{L}\\p{N}_])`, "gu");
    out = out.replace(pattern, "a person");
  }
  return out
    .replace(/(^|[.!?:]\s+)a track/g, (_match, lead: string) => `${lead}A track`)
    .replace(/(^|[.!?:]\s+)a person/g, (_match, lead: string) => `${lead}A person`);
}

/**
 * Mask a host log row for screen sharing: each seed reads "a track" and each
 * listed person "a person". The server lists the names the row shows.
 */
export function maskPeople(names: TrackNames, people: string[] | undefined, text: string): string {
  if (!names.hidden) {
    return text;
  }
  let out = maskNames(names, text);
  for (const person of [...(people ?? [])].sort((left, right) => right.length - left.length)) {
    // A row can name a person that the owner map does not know. Mask the
    // possessive forms first, so "Mira's track" never becomes "a person's
    // track" (D-124).
    out = maskTrackWords(out, person);
    // Whole words only: a person named Mark must not break "Marked as left".
    const pattern = new RegExp(`(?<![\\p{L}\\p{N}_])${escaped(person)}(?![\\p{L}\\p{N}_])`, "gu");
    out = out.replace(pattern, "a person");
  }
  return out.replace(/^a person/, "A person");
}

export function useTrackNames(): TrackNames {
  return useContext(TrackNamesContext);
}

/** Bound helpers for one render. */
export function useTrackName() {
  const names = useTrackNames();
  return {
    names,
    name: (code: string, round?: number | null) => trackName(names, code, round),
    Name: (code: string, round?: number | null) => capital(trackName(names, code, round)),
    mask: (text: string) => maskNames(names, text),
  };
}
