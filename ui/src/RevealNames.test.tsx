// The reveal header always states whether names are visible, and the stream-safe
// note lists what stays on screen.
import { describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import { RevealView } from "./views/Reveal";
import type { RevealAlbumTrack, RevealPackage } from "./types";

function track(): RevealAlbumTrack {
  return {
    position: 1,
    trackCode: "S4K2M",
    title: "Low Tide",
    seedOwnerId: "user-ari",
    seedOwnerName: "Ari",
    credits: [
      {
        round: 0,
        participantId: "user-noor",
        displayName: "Noor",
        status: "Submitted",
        fillIn: false,
      },
    ],
    comments: [],
    versions: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 1 },
  };
}

function packageWith(published: boolean): RevealPackage {
  return {
    eventName: "The long way around",
    eventState: published ? "Reveal" : "Active",
    published,
    publishBlockers: [],
    album: [track()],
  };
}

function renderReveal(streamSafe: boolean, published = false) {
  render(
    <RevealView
      data={packageWith(published)}
      streamSafe={streamSafe}
      onStreamSafeChange={() => undefined}
      onSetTitle={vi.fn().mockResolvedValue(undefined)}
      onAddComment={vi.fn().mockResolvedValue(undefined)}
      onRedact={vi.fn().mockResolvedValue(undefined)}
      onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
      onAction={() => undefined}
      onExport={vi.fn().mockResolvedValue(undefined)}
      onGoToMission={() => undefined}
    />,
  );
}

describe("the names state is always visible", () => {
  it.each([false, true])("shows the visible chip before the publish (%s)", (published) => {
    renderReveal(false, published);
    expect(screen.getByText("Names visible")).toBeInTheDocument();
    expect(screen.queryByText("Names hidden")).toBeNull();
  });

  it("shows the hidden chip in stream-safe mode", () => {
    renderReveal(true);
    expect(screen.getByText("Names hidden")).toBeInTheDocument();
    expect(screen.queryByText("Names visible")).toBeNull();
  });

  // The toggle help once said "Hides participant names" while the names were
  // on screen.
  it.each([
    { streamSafe: false, state: "Participant names are visible on this screen." },
    { streamSafe: true, state: "Participant names are hidden on this screen." },
  ])("describes the current state for streamSafe=$streamSafe", ({ streamSafe, state }) => {
    renderReveal(streamSafe);
    expect(document.getElementById("stream-safe-help")).toHaveTextContent(state);
  });
});

describe("the stream-safe note lists what stays visible", () => {
  it.each([
    { streamSafe: true, published: false },
    { streamSafe: true, published: true },
  ])(
    "names the titles, the codes, and the seed owner words (published=$published)",
    ({ streamSafe, published }) => {
      renderReveal(streamSafe, published);
      const note = screen.getByText(/names are hidden on this screen only/i);
      expect(note).toHaveTextContent(/titles, track codes, and “Seed owner” stay visible/i);
    },
  );
});

describe("the host comment author", () => {
  it("starts on Host (you)", () => {
    renderReveal(false);
    const author = screen.getByLabelText("Author") as HTMLSelectElement;
    expect(within(author).getByRole("option", { name: "Host (you)" })).toBeInTheDocument();
    expect(author.value).toBe("host");
  });
});
