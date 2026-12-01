import { describe, expect, it } from "vitest";
import {
  CLAIM_CAP_COLUMN,
  claimCapColumnValue,
  claimCapSentence,
  editorsPerTrack,
} from "./claimCap";

// TODO(scenario): map "The host reads one claim cap sentence" after approval.
// MSW-206: one source for the sentence in Basics, the review row, and the
// People column. A host can repeat the sentence without opening Help.
describe("claim cap copy", () => {
  it("says what the cap does with the real numbers", () => {
    expect(claimCapSentence({ cap: 2, people: 10, tracks: 20 })).toBe(
      "Each person edits at most 2 tracks. The event has 20 tracks, so each track gets about 1 editor.",
    );
    expect(claimCapSentence({ cap: 7, people: 12, tracks: 12 })).toBe(
      "Each person edits at most 7 tracks. The event has 12 tracks, so each track gets about 7 editors.",
    );
    expect(claimCapSentence({ cap: 1, people: 4, tracks: 8 })).toBe(
      "Each person edits at most 1 track. The event has 8 tracks, so each track gets about 1 editor.",
    );
    // MSW-285: a track has only people - 1 possible editors, never 20.
    expect(claimCapSentence({ cap: 20, people: 10, tracks: 10 })).toBe(
      "Each person edits at most 20 tracks. The event has 10 tracks, so each track gets about 9 editors.",
    );
  });

  it("does not invent an editors number before the roster is known", () => {
    expect(claimCapSentence({ cap: 3, people: null, tracks: 8 })).toBe(
      "Each person edits at most 3 tracks.",
    );
  });

  it("names the cap without a used count that fill-ins would break", () => {
    expect(CLAIM_CAP_COLUMN).toBe("Claim cap");
    expect(claimCapColumnValue(2)).toBe("at most 2");
    expect(claimCapColumnValue(1)).toBe("at most 1");
  });

  it("rounds the editors per track to a whole number", () => {
    expect(editorsPerTrack(2, 5, 3)).toBe(3);
    expect(editorsPerTrack(20, 10, 10)).toBe(9);
    expect(editorsPerTrack(0, 5, 3)).toBeNull();
    expect(editorsPerTrack(2, 0, 3)).toBeNull();
    expect(editorsPerTrack(2, 1, 3)).toBeNull();
    expect(editorsPerTrack(2, 5, 0)).toBeNull();
  });
});
