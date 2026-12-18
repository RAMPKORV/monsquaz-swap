// R1 #3: a reveal opened while rounds remain is a preview. The newest version
// is the latest, not the final one, and the open round is not a decision.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { RevealView } from "./views/Reveal";
import type { EventSummary, QueueOverview, RevealAlbumTrack, RevealPackage } from "./types";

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
        "Preview. Round 3 of 12 is still running. You can check titles and credits now.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/still needs? a decision/)).toBeNull();
    expect(screen.getByText(/· Latest/)).toBeInTheDocument();
    expect(screen.queryByText(/· Final/)).toBeNull();
    // D-113: an untitled track names its seed owner, never its code.
    expect(screen.getAllByText("Ari's track").length).toBeGreaterThan(0);
    expect(document.body.textContent).not.toContain("S7F3A");
  });

  it("says Final once every round is complete", () => {
    renderReveal("rounds-complete");
    expect(screen.queryByText(/^Preview\./)).toBeNull();
    expect(screen.getByText(/· Final/)).toBeInTheDocument();
  });
});

describe("the queue title window on the reveal preview", () => {
  const dueAt = 1_700_000_000;
  const queue = {
    done: false,
    stopped: true,
    titlesDueAt: dueAt,
  } as QueueOverview;

  function renderQueue(
    stage: EventSummary["stage"],
    titlesPassed: boolean,
    blockers: RevealPackage["publishBlockers"],
    seedRoundOpen = false,
    over: Partial<QueueOverview> = {},
  ) {
    window.history.pushState({}, "", "/?demo=1");
    render(
      <RevealView
        data={{ ...data, publishBlockers: blockers }}
        event={
          {
            mode: "Queue",
            phase: "exchange-round",
            stage,
            round: 3,
            totalRounds: 12,
            seedRoundOpen,
          } as EventSummary
        }
        mode="Queue"
        streamSafe={false}
        queue={{ ...queue, titlesPassed, ...over }}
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

  // R9 #3: the server's pause-aware answer wins. A due time that passed on
  // the wall clock while paused has not ended.
  it("waits on a paused window after its stored due time", () => {
    renderQueue("Paused", false, data.publishBlockers);
    const text = document.body.textContent ?? "";
    expect(text).toContain("The title window waits until you resume the event in Mission control.");
    expect(text).not.toContain("The title window ended");
  });

  // R9 #4: Publish opens after the last open turn, even after the window.
  it("names the window end but no publish while a turn is open", () => {
    renderQueue("Active", true, data.publishBlockers);
    const text = document.body.textContent ?? "";
    expect(text).toContain("The title window ended");
    expect(text).toContain("Publish opens when the last open turn ends.");
    expect(text).not.toContain("or publish");
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });

  // R9 #1: a paused signup has no queue to stop, so the reveal card offers
  // no stop that would publish a seed-only album.
  // R10 #5: the card also never names the Stop that is absent.
  it("offers no Stop during a paused signup and says the queue has not started", () => {
    renderQueue("Paused", false, data.publishBlockers, true, {
      stopped: false,
      done: false,
      titlesDueAt: null,
      nextWave: 1,
    });
    expect(screen.queryByRole("button", { name: "Stop the queue" })).toBeNull();
    const gate = document.querySelector(".reveal-gate")!;
    expect(gate.textContent ?? "").toContain("The queue has not started.");
    expect(gate.textContent ?? "").not.toContain("or when you stop it");
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });

  // R10 #5: with no blockers, the pre-start page used to enable Publish with
  // no gate. The engine refuses that publish with QueueNotDone.
  // scenario: The reveal preview before the queue starts names no Stop
  it("keeps Publish off before the first batch and names no Stop", () => {
    renderQueue("Join phase", false, [], false, {
      stopped: false,
      done: false,
      titlesDueAt: null,
      nextWave: 1,
    });
    const gate = document.querySelector(".reveal-gate")!;
    expect(gate.textContent ?? "").toContain("The queue has not started.");
    expect(gate.textContent ?? "").toContain("You can check titles and credits now.");
    expect(gate.textContent ?? "").not.toContain("Publish opens");
    expect(gate.textContent ?? "").not.toMatch(/still running|or when you stop it|Stop/);
    expect(screen.queryByRole("button", { name: "Stop the queue" })).toBeNull();
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeDisabled();
  });

  it("can say publish when no blocker remains", () => {
    renderQueue("Active", true, []);
    expect(document.body.textContent ?? "").toContain("or publish");
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeEnabled();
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

  it("stops Extend after the two-extension limit", () => {
    window.history.pushState({}, "", "/?demo=1");
    const decision = {
      id: "host-d1",
      kind: "Deadline" as const,
      title: "Priya missed the deadline for Ari's track",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: "S7F3A",
      roundNo: 3,
      extensionsUsed: 2,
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
    const extend = within(list).getByRole("button", { name: "Extend 6 hours" });
    expect(extend).toBeDisabled();
    expect(extend).toHaveAccessibleDescription("A turn can be extended 2 times only.");
  });
});

describe("the reveal comment form follows the selected track", () => {
  const track = (
    position: number,
    code: string,
    owner: string,
    credit?: string,
  ): RevealAlbumTrack => ({
    position,
    trackCode: code,
    title: `Track ${position}`,
    seedOwnerId: `user-${owner.toLowerCase()}`,
    seedOwnerName: owner,
    credits: credit
      ? [
          {
            round: 2,
            participantId: `user-${credit.toLowerCase()}`,
            displayName: credit,
            status: "Submitted",
            fillIn: false,
          },
        ]
      : [],
    comments: [],
    versions: [],
    stats: { edits: 1, fillIns: 0, skips: 0, contributors: 1 },
  });
  const first = track(1, "S7F3A", "Ari", "Mira");
  const second = track(2, "S9X2Q", "Noor");
  const pack = (album: RevealAlbumTrack[]): RevealPackage => ({
    eventName: "Night Shift Vol. 2",
    eventState: "Active",
    published: false,
    publishBlockers: [],
    album,
  });
  const event = {
    mode: "Classic",
    phase: "rounds-complete",
    round: 3,
    totalRounds: 12,
  } as EventSummary;

  function view(album: RevealAlbumTrack[], onAddComment = vi.fn()) {
    return (
      <RevealView
        data={pack(album)}
        event={event}
        mode="Classic"
        streamSafe={false}
        onStreamSafeChange={() => {}}
        onSetTitle={vi.fn().mockResolvedValue(undefined)}
        onAddComment={onAddComment}
        onRedact={vi.fn().mockResolvedValue(undefined)}
        onPublish={vi.fn().mockResolvedValue({ published: true, blocked: [] })}
        onAction={() => {}}
        onExport={vi.fn().mockResolvedValue(undefined)}
        onGoToMission={() => {}}
      />
    );
  }

  it("clears the author and the body when the selected track changes", () => {
    render(view([first, second]));
    fireEvent.change(screen.getByLabelText("Author"), { target: { value: "user-mira" } });
    fireEvent.change(screen.getByLabelText("Comment or answer"), {
      target: { value: "Loved it." },
    });
    const album = screen.getByRole("navigation", { name: "Album order" });
    fireEvent.click(within(album).getAllByRole("button")[1]!);
    expect(screen.getByLabelText("Author")).toHaveValue("host");
    expect(screen.getByLabelText("Comment or answer")).toHaveValue("");
  });

  it("disables Add when the chosen author is not on this track", () => {
    const { rerender } = render(view([first, second]));
    fireEvent.change(screen.getByLabelText("Author"), { target: { value: "user-mira" } });
    fireEvent.change(screen.getByLabelText("Comment or answer"), {
      target: { value: "Loved it." },
    });
    expect(screen.getByRole("button", { name: "Add comment" })).toBeEnabled();
    rerender(view([{ ...first, credits: [] }, second]));
    expect(screen.getByRole("button", { name: "Add comment" })).toBeDisabled();
  });
});
