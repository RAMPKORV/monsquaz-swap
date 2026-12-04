import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { CompareDialog } from "./CompareDialog";
import { compareTurns } from "./compare";
import { previewUrl } from "../data/client";
import { TrackNamesContext } from "../trackNames";
import type { RevealAlbumTrack, RevealVersion } from "../types";

vi.mock("../data/client", () => ({
  // The real app turns an opaque token into a swap-preview URL (invariant 6).
  previewUrl: vi.fn((fileId: string) => `http://swap-preview.localhost/${fileId}`),
}));

function version(overrides: Partial<RevealVersion>): RevealVersion {
  return {
    version: 1,
    holderId: "u-mira",
    holderName: "Mira",
    role: "seed",
    round: null,
    fileId: "aa11",
    extension: "it",
    createdAt: 0,
    playable: true,
    finalVersion: false,
    extraMaterial: false,
    ...overrides,
  };
}

const album: RevealAlbumTrack[] = [
  {
    position: 1,
    trackCode: "T1",
    title: null,
    seedOwnerId: "u-mira",
    seedOwnerName: "Mira",
    credits: [],
    comments: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 2 },
    versions: [
      version({}),
      version({
        version: 2,
        holderId: "u-noor",
        holderName: "Noor",
        role: "edit",
        round: 0,
        fileId: "bb22",
        late: true,
        summary: {
          length: "2:10",
          change: "2 patterns added",
          newNames: ["Riser"],
          summarised: true,
        },
      }),
    ],
  },
];

let play: ReturnType<typeof vi.spyOn>;
let pause: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  play = vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (
    this: HTMLMediaElement,
  ) {
    Object.defineProperty(this, "paused", { configurable: true, value: false });
    this.dispatchEvent(new Event("play"));
    return Promise.resolve();
  });
  pause = vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (
    this: HTMLMediaElement,
  ) {
    Object.defineProperty(this, "paused", { configurable: true, value: true });
    this.dispatchEvent(new Event("pause"));
  });
});

afterEach(() => {
  play.mockRestore();
  pause.mockRestore();
});

function open(hidden = false) {
  return render(
    <TrackNamesContext.Provider value={{ owners: { T1: "Mira" }, hidden }}>
      <CompareDialog
        title="Compare before and after"
        turns={compareTurns(album)}
        roundLabel={(round) => `Round ${(round ?? 0) + 2}`}
        onClose={() => undefined}
      />
    </TrackNamesContext.Provider>,
  );
}

describe("the A/B compare player (D-123)", () => {
  // scenario: The host compares the version before and after a turn
  it("plays both versions from preview URLs and never from a path", () => {
    open();
    const dialog = screen.getByRole("dialog", { name: "Compare before and after" });
    const decks = Array.from(dialog.querySelectorAll("audio"));
    expect(decks.map((deck) => deck.getAttribute("src"))).toEqual([
      previewUrl("aa11"),
      previewUrl("bb22"),
    ]);
    for (const deck of decks) {
      expect(deck.getAttribute("src")).toMatch(/^http:\/\/swap-preview\.localhost\/[0-9a-f]+$/);
    }
    expect(within(dialog).getByText("2 patterns added")).toBeInTheDocument();
    expect(within(dialog).getByText("late")).toBeInTheDocument();
    expect(within(dialog).getByText(/Mira's track · Round 2 · Noor/)).toBeInTheDocument();
  });

  it("switches A and B at the same position with buttons and keys", () => {
    open();
    const dialog = screen.getByRole("dialog");
    const [before, after] = Array.from(dialog.querySelectorAll("audio"));
    const a = within(dialog).getByRole("button", { name: "A: version before, v1" });
    const b = within(dialog).getByRole("button", { name: "B: version after, v2" });
    expect(a).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(within(dialog).getByRole("button", { name: "Play A" }));
    expect(play).toHaveBeenCalledTimes(1);
    expect(within(dialog).getByRole("button", { name: "Pause A" })).toBeInTheDocument();
    before!.currentTime = 33;

    fireEvent.click(b);
    expect(b).toHaveAttribute("aria-pressed", "true");
    expect(before!.paused).toBe(true);
    expect(after!.currentTime).toBe(33);
    expect(play).toHaveBeenCalledTimes(2);
    expect(within(dialog).getByRole("button", { name: "Pause B" })).toBeInTheDocument();

    fireEvent.keyDown(dialog.querySelector(".compare")!, { key: "a" });
    expect(a).toHaveAttribute("aria-pressed", "true");
    fireEvent.keyDown(dialog.querySelector(".compare")!, { key: " " });
    expect(pause).toHaveBeenCalled();
  });

  // scenario: The compare view puts focus on Play
  it("focuses Play on open and scopes A/B/Space to the dialog", async () => {
    open();
    const dialog = screen.getByRole("dialog");
    const playButton = within(dialog).getByRole("button", { name: "Play A" });
    await waitFor(() => expect(playButton).toHaveFocus());
    // Space starts playback from the focused Play control.
    fireEvent.keyDown(playButton, { key: " " });
    expect(play).toHaveBeenCalled();
    // A and B switch the side from any non-text control, including Play.
    fireEvent.keyDown(playButton, { key: "b" });
    expect(within(dialog).getByRole("button", { name: "B: version after, v2" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    // A select keeps its own keys: the Turn picker type-ahead must win.
    const select = within(dialog).queryByRole("combobox");
    if (select) {
      fireEvent.keyDown(select, { key: "a" });
      expect(within(dialog).getByRole("button", { name: "B: version after, v2" })).toHaveAttribute(
        "aria-pressed",
        "true",
      );
    }
  });

  it("hides the editor's name for screen sharing", () => {
    open(true);
    const dialog = screen.getByRole("dialog");
    expect(dialog.textContent).not.toMatch(/Noor|Mira/);
    // D-127: the new pattern names can give a person away, so they hide too.
    expect(dialog.textContent).not.toContain("New names");
    expect(dialog.textContent).not.toContain("Riser");
  });
});
