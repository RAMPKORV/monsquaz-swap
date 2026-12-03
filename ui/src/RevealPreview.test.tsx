// R1 #3: a reveal opened while rounds remain is a preview. The newest version
// is the latest, not the final one, and the open round is not a decision.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { RevealView } from "./views/Reveal";
import type { EventSummary, RevealAlbumTrack, RevealPackage } from "./types";

const album: RevealAlbumTrack[] = [
  {
    position: 1,
    trackCode: "S7F3A",
    title: null,
    seedOwnerId: "user-ari",
    seedOwnerName: "Ari",
    credits: [],
    comments: [],
    versions: [
      {
        version: 1,
        holderId: "user-ari",
        holderName: "Ari",
        role: "seed",
        round: 1,
        fileId: "f1",
        extension: "it",
        createdAt: 1,
        playable: false,
        finalVersion: false,
        extraMaterial: false,
      },
      {
        version: 2,
        holderId: "user-noor",
        holderName: "Noor",
        role: "edit",
        round: 2,
        fileId: "f2",
        extension: "it",
        createdAt: 2,
        playable: false,
        finalVersion: true,
        extraMaterial: false,
      },
    ],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 2 },
  },
];

const data: RevealPackage = {
  eventName: "Night Shift Vol. 2",
  eventState: "Active",
  published: false,
  publishBlockers: [
    { message: "Round 3, Ari's track: no final file from Priya.", trackCode: "S7F3A", roundNo: 3 },
    { message: "Rounds 4 to 12 have not opened yet.", trackCode: null, roundNo: null },
  ],
  album,
};

function renderReveal(phase: EventSummary["phase"]) {
  // Demo mode serves previews without the Tauri bridge.
  window.history.pushState({}, "", "/?demo=1");
  const event = { mode: "Classic", phase, round: 3, totalRounds: 12 } as EventSummary;
  render(
    <RevealView
      data={data}
      event={event}
      mode="Classic"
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

describe("the reveal preview while rounds remain", () => {
  // scenario: The reveal preview says that rounds remain
  it("says Preview and Latest, and counts no open turn as a decision", () => {
    renderReveal("exchange-round");
    expect(
      screen.getByText(
        "Preview. Round 3 of 12 is still running. You can check titles and credits now. Publish opens after the last round.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/still needs? a decision/)).toBeNull();
    expect(screen.getByText(/· Latest/)).toBeInTheDocument();
    expect(screen.queryByText(/· Final/)).toBeNull();
    // D-113: an untitled track names its seed owner, never its code.
    expect(screen.getAllByText("Untitled · Ari's track").length).toBeGreaterThan(0);
    expect(document.body.textContent).not.toContain("S7F3A");
  });

  it("says Final once every round is complete", () => {
    renderReveal("rounds-complete");
    expect(screen.queryByText(/^Preview\./)).toBeNull();
    expect(screen.getByText(/· Final/)).toBeInTheDocument();
  });
});

describe("the blocked turns list", () => {
  it("offers Extend on a blocking turn that has a deadline card", () => {
    window.history.pushState({}, "", "/?demo=1");
    const onDecision = vi.fn();
    const decision = {
      id: "host-d1",
      kind: "Deadline" as const,
      title: "Priya missed the deadline for Ari's track",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: "S7F3A",
      roundNo: 3,
    };
    render(
      <RevealView
        data={data}
        event={
          { mode: "Classic", phase: "exchange-round", round: 3, totalRounds: 12 } as EventSummary
        }
        mode="Classic"
        streamSafe={false}
        decisions={[decision]}
        onDecision={onDecision}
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
    const list = document.getElementById("publish-blockers")!;
    fireEvent.click(within(list).getByRole("button", { name: "Extend 6 hours" }));
    expect(onDecision).toHaveBeenCalledWith(decision, "extend", 6);
  });
});
