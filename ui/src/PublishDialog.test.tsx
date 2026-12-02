// The publish dialog puts the fix before the post preview, says what the
// engine really posts for an untitled track, and never claims a gate that the
// engine does not run.
import type { ComponentProps } from "react";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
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
});

describe("the publish dialog untitled copy", () => {
  // The engine publishes the track code as the title when no title exists, so
  // the post reads "**S37GD2** (S37GD2)". The dialog says so.
  it("states what the engine posts for one untitled track", () => {
    const dialog = renderDialog({ album: [track(1, "S4K2M", null)] });
    expect(dialog).toHaveTextContent(
      "The bot uses the code as the title: the post reads “S4K2M (S4K2M)”.",
    );
    expect(dialog).not.toHaveTextContent("Untitled ·");
  });

  it("prints no placeholder when two or more tracks have no title", () => {
    const dialog = renderDialog();
    expect(dialog).not.toHaveTextContent(/\bCODE\b/);
    expect(dialog).toHaveTextContent("S4K2M (S4K2M)");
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
  it("never claims that pending late seeds block the publish", () => {
    const dialog = renderDialog({ pendingLateSeeds: 2 });
    expect(dialog).not.toHaveTextContent(/before you publish/i);
    expect(dialog).toHaveTextContent(/the reveal publishes without them/i);
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeEnabled();
  });

  it("uses the singular for one pending late seed", () => {
    const dialog = renderDialog({ pendingLateSeeds: 1 });
    expect(dialog).toHaveTextContent(/the reveal publishes without it/i);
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
