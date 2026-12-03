/**
 * MSW-206: the one place that says what a claim cap does.
 *
 * The claim cap counts planned turns. A fill-in turn does not consume it, so a
 * used-of-cap fraction in the people list contradicts the bot's "you took all N
 * tracks you can get" DM. The column states the cap, and never a used count.
 *
 * Basics, the review row, and the People column read these functions. A copy
 * test ties the three places to them.
 */

/** The cap, and the people facts that turn it into plain numbers. */
export type ClaimCapFacts = {
  cap: number | null;
  /** Everyone, or null before the people exist. */
  people: number | null;
  /** Seeded tracks, or null before the people exist. */
  tracks: number | null;
};

/** How many people edit each track, rounded to the nearest whole number. */
export function editorsPerTrack(cap: number, people: number, tracks: number): number | null {
  if (
    !Number.isInteger(cap) ||
    !Number.isInteger(people) ||
    !Number.isInteger(tracks) ||
    cap < 1 ||
    people < 2 ||
    tracks < 1
  ) {
    return null;
  }
  // A track can never get more editors than people who do not own it, and one
  // person can only edit their cap. Take the smaller (MSW-285).
  const editors = Math.max(1, Math.min(people - 1, Math.round((cap * people) / tracks)));
  return editors < 1 ? null : editors;
}

/** The sentence a host can repeat. One sentence per fact, no jargon. */
export function claimCapSentence({ cap, people, tracks }: ClaimCapFacts): string {
  if (cap === null) {
    return "Each person edits at most the number you set.";
  }
  const capPart = `Each person edits at most ${cap} ${cap === 1 ? "track" : "tracks"}.`;
  if (people === null || tracks === null) {
    return capPart;
  }
  const editors = editorsPerTrack(cap, people, tracks);
  if (editors === null) {
    return capPart;
  }
  return `${capPart} The event has ${tracks} ${
    tracks === 1 ? "track" : "tracks"
  }, so each track gets about ${editors} ${editors === 1 ? "editor" : "editors"}.`;
}

/** The People column. It names the limit, not a used count. */
export const CLAIM_CAP_COLUMN = "Claim cap";

/**
 * R3 #11: "claim cap" is a queue word. In rounds mode each person picks how
 * many tracks to edit (D-117), so the host reads "tracks to edit".
 */
export function capWords(mode: "Classic" | "Queue" | undefined) {
  return mode === "Queue"
    ? {
        column: CLAIM_CAP_COLUMN,
        total: (cap: number) => `claim cap ${cap}`,
        action: "Change claim cap…",
        set: "Set claim cap",
        unchanged: "The claim cap was not changed.",
      }
    : {
        column: "Tracks to edit",
        total: (cap: number) => `edits up to ${cap} ${cap === 1 ? "track" : "tracks"}`,
        action: "Change tracks to edit…",
        set: "Set tracks to edit",
        unchanged: "The number of tracks was not changed.",
      };
}

/** The People cell. */
export function claimCapColumnValue(cap: number): string {
  return `at most ${cap}`;
}
