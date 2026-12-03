import { describe, expect, it, vi } from "vitest";
import { compareTurns, handOver, type Deck } from "./compare";
import type { RevealAlbumTrack, RevealVersion } from "../types";

function version(overrides: Partial<RevealVersion>): RevealVersion {
  return {
    version: 1,
    holderId: "u-mira",
    holderName: "Mira",
    role: "seed",
    round: null,
    fileId: "token-1",
    extension: "it",
    createdAt: 0,
    playable: true,
    finalVersion: false,
    extraMaterial: false,
    ...overrides,
  };
}

const track: RevealAlbumTrack = {
  position: 1,
  trackCode: "T1",
  title: null,
  seedOwnerId: "u-mira",
  seedOwnerName: "Mira",
  credits: [],
  comments: [],
  stats: { edits: 2, fillIns: 0, skips: 0, contributors: 3 },
  versions: [
    version({ version: 1, fileId: "token-1" }),
    version({
      version: 2,
      holderId: "u-noor",
      holderName: "Noor",
      role: "edit",
      round: 0,
      fileId: "token-2",
    }),
    // A rewind kept v3 as a B-side; v4 was made from v2.
    version({
      version: 3,
      holderId: "u-eli",
      holderName: "Eli",
      role: "edit",
      round: 1,
      fileId: "token-3",
      extraMaterial: true,
    }),
    version({
      version: 4,
      holderId: "u-eli",
      holderName: "Eli",
      role: "edit",
      round: 1,
      fileId: "token-4",
      late: true,
    }),
  ],
};

describe("compareTurns (D-123)", () => {
  it("pairs each submitted edit with the version its editor received", () => {
    const turns = compareTurns([track]);
    expect(turns.map((turn) => [turn.before.fileId, turn.after.fileId])).toEqual([
      ["token-1", "token-2"],
      ["token-2", "token-4"],
    ]);
    expect(turns[1]!.late).toBe(true);
  });

  it("filters by person and by round", () => {
    expect(compareTurns([track], { holderId: "u-noor" })).toHaveLength(1);
    expect(compareTurns([track], { round: 1 })[0]!.holderName).toBe("Eli");
    expect(compareTurns([track], { holderId: "u-mira" })).toEqual([]);
  });
});

function deck(overrides: Partial<Deck> = {}): Deck & { play: ReturnType<typeof vi.fn> } {
  const state = { currentTime: 0, paused: true, duration: 90, ...overrides };
  return {
    get currentTime() {
      return state.currentTime;
    },
    set currentTime(value: number) {
      state.currentTime = value;
    },
    get paused() {
      return state.paused;
    },
    get duration() {
      return state.duration;
    },
    pause: vi.fn(() => {
      state.paused = true;
    }),
    play: vi.fn(() => {
      state.paused = false;
      return Promise.resolve();
    }),
  };
}

describe("handOver: A/B at the same position (D-123)", () => {
  // scenario: The host compares the version before and after a turn
  it("moves a playing deck's position to the other deck and keeps playing", () => {
    const before = deck({ currentTime: 42.5, paused: false });
    const after = deck();
    handOver(before, after);
    expect(before.paused).toBe(true);
    expect(after.currentTime).toBe(42.5);
    expect(after.play).toHaveBeenCalledTimes(1);
  });

  it("keeps a paused deck paused", () => {
    const after = deck();
    handOver(deck({ currentTime: 10 }), after);
    expect(after.currentTime).toBe(10);
    expect(after.play).not.toHaveBeenCalled();
  });

  it("stops at the end of a shorter version", () => {
    const after = deck({ duration: 30 });
    handOver(deck({ currentTime: 75, paused: false }), after);
    expect(after.currentTime).toBe(30);
  });

  it("keeps the position when the other version has no length yet", () => {
    const after = deck({ duration: Number.NaN });
    handOver(deck({ currentTime: 12 }), after);
    expect(after.currentTime).toBe(12);
  });
});
