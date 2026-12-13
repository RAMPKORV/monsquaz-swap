import { describe, expect, it } from "vitest";
import { trackLabel } from "./untitled";
import type { RevealAlbumTrack } from "./types";

function track(over: Partial<RevealAlbumTrack>): RevealAlbumTrack {
  return {
    position: 3,
    trackCode: "SAAAA",
    title: null,
    seedOwnerId: "u1",
    seedOwnerName: "Ari",
    credits: [],
    comments: [],
    versions: [],
    stats: { edits: 0, fillIns: 0, skips: 0, contributors: 1 },
    ...over,
  };
}

describe("untitled labels", () => {
  // scenario: A hidden owner's untitled track is not named after them
  it("does not turn a hidden credit into a person's track", () => {
    expect(trackLabel(track({ seedOwnerName: "Removed participant" }))).toBe("Untitled track 3");
  });

  it("names a normal seed owner's track", () => {
    expect(trackLabel(track({}))).toBe("Ari's track");
  });
});
