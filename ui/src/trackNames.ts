import { createContext, useContext } from "react";

/**
 * D-113/D-122: the host sees a track by its owner ("Mira's track"), never by
 * its code; "seed" names only the Round 1 file. The code stays in internal
 * data, exports, and logs. With names hidden for screen sharing, every owner
 * reads "a track".
 */
export type TrackNames = {
  /** Track code to seed owner display name. */
  owners: Record<string, string>;
  /** The host hid names for screen sharing. */
  hidden: boolean;
  /** Turn the screen-sharing mask on or off, for every view. */
  setHidden?: (hidden: boolean) => void;
};

export const TrackNamesContext = createContext<TrackNames>({ owners: {}, hidden: false });

/** "Mira's track" from an owner name (D-122). */
export function trackOf(owner: string): string {
  return `${owner}'s track`;
}

/**
 * The host label for one track: "Mira's track", or "Mira's track · Round 3"
 * where the round matters. Hidden names read "a track".
 */
export function trackName(names: TrackNames, code: string, round?: number | null): string {
  const owner = names.owners[code];
  const base = names.hidden || !owner ? "a track" : trackOf(owner);
  return round != null ? `${base} · Round ${round}` : base;
}

/** The label at the start of a sentence. */
export function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/**
 * Mask server copy for screen sharing. Each "Mira's track" (or an engine
 * line's "Mira's seed") becomes "a track", and a sentence that starts with
 * one keeps its capital.
 */
export function maskNames(names: TrackNames, text: string): string {
  if (!names.hidden) {
    return text;
  }
  let out = text;
  for (const owner of new Set(Object.values(names.owners))) {
    out = out.split(trackOf(owner)).join("a track").split(`${owner}'s seed`).join("a track");
  }
  return out.replace(/(^|[.!?:]\s+)a track/g, (_match, lead: string) => `${lead}A track`);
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
    out = out.split(person).join("a person");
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
