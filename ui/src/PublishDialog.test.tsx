// The publish dialog puts the fix before the post preview, says what the
// engine really posts for an untitled track, and never claims a gate that the
// engine does not run.
import type { ComponentProps } from "react";
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { PublishDialog } from "./PublishDialog";
import type { RevealAlbumTrack } from "./types";

function track(position: number, code: string, title: string | null): RevealAlbumTrack {
  return {
    position,
    trackCode: code,
    title,
    seedOwnerId: `user-${position}`,
    seedOwnerName: "Ari",
    credits: [],
    comments: [],
    versions: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 1 },
  };
}

const posts = [
  "Night Shift Vol. 2 — reveal\n**Ninth Order** (SUENNZ)\nStarted by Zeynep · edited by R2 Noor",
];

function renderDialog(overrides: Partial<ComponentProps<typeof PublishDialog>> = {}): HTMLElement {
  render(
    <PublishDialog
      album={[track(1, "S4K2M", null), track(2, "S7F3A", null)]}
      posts={posts}
      onSetTitle={vi.fn().mockResolvedValue(undefined)}
      onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
      onClose={() => undefined}
      onReviewTurns={() => undefined}
      {...overrides}
    />,
  );
  return screen.getByRole("dialog", { name: "Publish the reveal?" });
}

describe("the publish dialog ordering", () => {
  it("puts the untitled fix above the post preview", () => {
    const dialog = renderDialog();
    const fix = within(dialog).getByText(/2 tracks have no title\./);
    const preview = within(dialog).getByRole("heading", { name: "What the bot posts" });
    expect(fix.compareDocumentPosition(preview) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  // R10 #3: the shared dialog blocks Publish when the event has no tracks.
  // scenario: The publish dialog blocks a reveal with no tracks
  it("blocks Publish when the event has no tracks", () => {
    const onPublish = vi.fn().mockResolvedValue({ published: true, blocked: [] });
    const dialog = renderDialog({ album: [], posts: [], onPublish });
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
    expect(dialog).toHaveTextContent(
      "The event has no tracks. Publish opens after the event has tracks.",
    );
    fireEvent.click(within(dialog).getByRole("button", { name: "Publish reveal" }));
    expect(onPublish).not.toHaveBeenCalled();
  });

  it("keeps the naming flow beside the fix", async () => {
    const onSetTitle = vi.fn().mockResolvedValue(undefined);
    const dialog = renderDialog({
      album: [track(1, "S4K2M", null)],
      onSetTitle,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Name this track" }));
    fireEvent.change(within(dialog).getByLabelText("Title for track 1"), {
      target: { value: "Low Tide" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save title" }));
    expect(onSetTitle).toHaveBeenCalledWith("S4K2M", "Low Tide");
  });

  it("cannot be dismissed while the publish runs", async () => {
    let finish: (result: { published: boolean; blocked: [] }) => void = () => undefined;
    const onClose = vi.fn();
    const dialog = renderDialog({
      album: [track(1, "S4K2M", "Low Tide")],
      onClose,
      onPublish: () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Publish reveal" }));
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeDisabled();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.getByRole("dialog", { name: "Publish the reveal?" })).toBeInTheDocument();
    await act(async () => finish({ published: true, blocked: [] }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });
});

describe("the queue publish gate (D-124)", () => {
  it("counts and names the tracks that are still out", () => {
    const dialog = renderDialog({
      mode: "Queue",
      blockers: [
        {
          message: "Mira's track still needs a turn.",
          trackCode: null,
          roundNo: null,
        },
        {
          message: "Noor's track still needs a turn.",
          trackCode: null,
          roundNo: null,
        },
      ],
    });
    expect(dialog).toHaveTextContent("2 tracks are still out.");
    expect(dialog).toHaveTextContent("Publish stays off until the queue is done.");
    expect(within(dialog).getByText("Mira's track still needs a turn.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
    expect(
      within(dialog).getByRole("button", { name: "Open mission control" }),
    ).toBeInTheDocument();
  });

  // scenario: Hide names masks the Publish dialog blockers
  it("masks each blocker while names are hidden", () => {
    const dialog = renderDialog({
      mode: "Queue",
      names: {
        owners: { S7F3A: "Mira" },
        people: ["Mira", "Noor"],
        hidden: true,
      },
      maskPosts: true,
      blockers: [
        {
          message: "Mira's track still needs a turn.",
          trackCode: null,
          roundNo: null,
        },
        {
          message: "Noor's track still needs a turn.",
          trackCode: null,
          roundNo: null,
        },
      ],
    });
    expect(dialog).toHaveTextContent("A track still needs a turn.");
    expect(dialog).not.toHaveTextContent(/Mira|Noor/);
  });
});

describe("the publish dialog untitled copy", () => {
  // D-113: the host never reads a track code. The dialog asks for a name.
  it("asks for a name for one untitled track and shows no code", () => {
    const dialog = renderDialog({ album: [track(1, "S4K2M", null)] });
    expect(dialog).toHaveTextContent(
      "1 track has no title. You can name it here before you publish.",
    );
    expect(dialog).not.toHaveTextContent("S4K2M");
    // D-125: the missing title is advisory, so Publish stays available.
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeEnabled();
  });

  it("prints no placeholder when two or more tracks have no title", () => {
    const dialog = renderDialog();
    expect(dialog).not.toHaveTextContent(/\bCODE\b/);
    expect(dialog).toHaveTextContent("You can name each one here before you publish.");
  });

  it("names each fix row by its position alone", () => {
    const dialog = renderDialog();
    const rows = within(dialog).getAllByRole("listitem");
    expect(rows[0]).toHaveTextContent("Track 1");
    expect(rows[0]).not.toHaveTextContent("S4K2M");
    expect(rows[1]).toHaveTextContent("Track 2");
    expect(rows[1]).not.toHaveTextContent("S7F3A");
  });
});

describe("the publish dialog gate claims", () => {
  it("keeps the publish off while a late seed waits", () => {
    const dialog = renderDialog({ pendingLateSeeds: 2 });
    expect(dialog).toHaveTextContent(/The reveal cannot publish until you decide/);
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });

  it("uses the singular for one pending late seed", () => {
    const dialog = renderDialog({ pendingLateSeeds: 1 });
    expect(dialog).toHaveTextContent("1 late seed waits for you.");
  });

  it("keeps the publish off while a turn waits", () => {
    const dialog = renderDialog({
      blockers: [{ message: "A turn waits.", trackCode: "S4K2M", roundNo: 2 }],
    });
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });
});

describe("the post preview", () => {
  // Visual and cold-start reviews, cycle 5: the host read **asterisks** and
  // thought they would post. The preview now draws the post as Discord does.
  it("draws bold text instead of the asterisks, and keeps the raw text", () => {
    renderDialog({
      posts: ["**Track one** (S4K2M)", "Seeded by Ari. Edited by Noor."],
    });
    expect(screen.getByText("Track one")).toBeInTheDocument();
    expect(screen.queryByText("**Track one**")).not.toBeInTheDocument();
    // One press away, the exact text stays readable for checking.
    expect(screen.getAllByText("Show as text")).toHaveLength(2);
  });
});
