// The host sees untitled tracks before the publish, with the count and the
// place to fix them. A published reveal shows the code for such a track.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { RevealView } from "./views/Reveal";
import type { RevealAlbumTrack, RevealPackage } from "./types";

function track(code: string, title: string | null): RevealAlbumTrack {
  return {
    position: 1,
    trackCode: code,
    title,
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

function packageWith(album: RevealAlbumTrack[]): RevealPackage {
  return {
    eventName: "The long way around",
    eventState: "Active",
    published: false,
    publishBlockers: [],
    album,
  };
}

function renderReveal(data: RevealPackage) {
  render(
    <RevealView
      data={data}
      streamSafe={false}
      onStreamSafeChange={() => {}}
      onSetTitle={vi.fn().mockResolvedValue(undefined)}
      onAddComment={vi.fn().mockResolvedValue(undefined)}
      onRedact={vi.fn().mockResolvedValue(undefined)}
      onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
      onAction={() => {}}
      onExport={vi.fn().mockResolvedValue(undefined)}
      onGoToMission={() => {}}
    />,
  );
}

describe("the reveal warns about untitled tracks", () => {
  // scenario: The publish dialog names each untitled track
  it("names the count and the fix path before the publish", () => {
    renderReveal(
      packageWith([track("S7F3A", "Midnight Draft"), track("S4K2M", null)]),
    );
    fireEvent.click(screen.getByRole("button", { name: "Publish reveal" }));
    const dialog = screen.getByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(within(dialog).getByText(/1 track has no title\./)).toBeInTheDocument();
    // MSW-254: the fix is in the dialog. Show names is for identities only.
    expect(dialog).not.toHaveTextContent(/Show names/i);
    // The engine publishes the code as the title, so the dialog says so.
    expect(dialog).toHaveTextContent("S4K2M (S4K2M)");
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Name this track" }),
    );
    expect(within(dialog).getByLabelText("Title for track 1")).toHaveFocus();
  });

  it("stays quiet when every track has a title", () => {
    renderReveal(
      packageWith([track("S7F3A", "Midnight Draft"), track("S4K2M", "Low Tide")]),
    );
    expect(screen.queryByText(/no title/)).not.toBeInTheDocument();
  });

  it("does not warn after the reveal is published", () => {
    renderReveal({
      ...packageWith([track("S7F3A", null)]),
      published: true,
      eventState: "Reveal",
    });
    expect(screen.queryByText(/no title/)).not.toBeInTheDocument();
  });
});

describe("the album list names each track", () => {
  // TODO(scenario): map "An untitled album row keeps its code and its seed owner" after approval.
  it("falls back to the code and shows the owner on the row", () => {
    renderReveal(
      packageWith([track("S4K2M", null), track("S7F3A", "Midnight Draft")]),
    );
    const album = screen.getByRole("navigation", { name: "Album order" });
    // Two untitled seeds must never read the same.
    const untitled = within(album).getByRole("button", {
      name: /Untitled · S4K2M/,
    });
    expect(within(untitled).getByText(/Ari · 1 edit/)).toBeInTheDocument();
    const titled = within(album).getByRole("button", {
      name: /Midnight Draft/,
    });
    expect(within(titled).getByText(/Ari · S7F3A · 1 edit/)).toBeInTheDocument();
    expect(within(album).queryByRole("button", { name: /Untitled track/ })).toBeNull();
  });
});

describe("the publish dialog recomputes its untitled count", () => {
  it("drops the warning and the album label after a name is saved", async () => {
    function Live() {
      const [data, setData] = useState(packageWith([track("S4K2M", null)]));
      return (
        <RevealView
          data={data}
          streamSafe={false}
          onStreamSafeChange={() => {}}
          onSetTitle={async (code, title) => {
            setData((current) => ({
              ...current,
              album: current.album.map((item) =>
                item.trackCode === code ? { ...item, title } : item,
              ),
            }));
          }}
          onAddComment={vi.fn().mockResolvedValue(undefined)}
          onRedact={vi.fn().mockResolvedValue(undefined)}
          onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
          onAction={() => {}}
          onExport={vi.fn().mockResolvedValue(undefined)}
          onGoToMission={() => {}}
        />
      );
    }
    render(<Live />);
    fireEvent.click(screen.getByRole("button", { name: "Publish reveal" }));
    const dialog = screen.getByRole("dialog", { name: "Publish the reveal?" });
    // The dialog states what the post reads, with the real code.
    expect(within(dialog).getByText(/S4K2M \(S4K2M\)/)).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Name this track" }),
    );
    fireEvent.change(within(dialog).getByLabelText("Title for track 1"), {
      target: { value: "Low Tide" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save title" }));
    await waitFor(() =>
      expect(within(dialog).queryByText(/has no title/)).not.toBeInTheDocument(),
    );
    expect(within(dialog).queryByText(/S4K2M \(S4K2M\)/)).not.toBeInTheDocument();
  });
});

describe("the blocker count", () => {
  it("counts round-level blockers, not only the turn rows", () => {
    // MSW-285: two turn blockers and one round blocker are three turns.
    const data: RevealPackage = {
      ...packageWith([track("S4K2M", "Low Tide")]),
      publishBlockers: [
        { message: "A turn waits.", trackCode: "S4K2M", roundNo: 2 },
        { message: "Another turn waits.", trackCode: "S7F3A", roundNo: 3 },
        { message: "Round 4 has no plan.", trackCode: null, roundNo: 4 },
      ],
    };
    renderReveal(data);
    const card = screen
      .getByRole("heading", { name: "Turns to resolve" })
      .closest("section")!;
    expect(within(card).getByText("3 turns")).toBeInTheDocument();
  });
});
