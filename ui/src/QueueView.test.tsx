import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { QueueView } from "./views/QueueView";
import type { EventSummary, QueueOverview } from "./types";

function event(over: Partial<EventSummary> = {}): EventSummary {
  return {
    id: "evt",
    name: "Autumn Queue",
    mode: "Queue",
    stage: "Active",
    phase: "exchange-round",
    participants: 4,
    seeded: 4,
    fillIns: 0,
    tracks: 4,
    round: 2,
    exchangeRounds: 9,
    totalRounds: 10,
    openSchedule: false,
    ...over,
  } as EventSummary;
}

function overview(over: Partial<QueueOverview> = {}): QueueOverview {
  return {
    tracks: 4,
    people: 4,
    exposedPairs: 1,
    possiblePairs: 12,
    offeredPairs: 1,
    claimedHandoffs: 2,
    targetHandoffs: 12,
    waitingClaims: 1,
    paused: 0,
    gapCount: 0,
    gapReasons: [],
    gaps: [],
    nextWave: 3,
    nextReleaseAt: 0,
    done: false,
    stopped: false,
    openTurns: 1,
    titlesDueAt: null,
    titlesPassed: false,
    tracksOut: 0,
    ...over,
  };
}

function open(data: { event?: Partial<EventSummary>; overview?: Partial<QueueOverview> } = {}) {
  return render(
    <QueueView
      event={event(data.event)}
      overview={overview(data.overview)}
      timezone="Europe/Stockholm"
      onAction={vi.fn()}
      onStopQueue={vi.fn().mockResolvedValue(undefined)}
      onOpenReveal={vi.fn()}
      onOpenMission={vi.fn()}
    />,
  );
}

// D-126/D-127: the Queue page reads the paused clock and the ended title
// window the same way Mission control does. A past instant is never a deadline.
describe("the queue title window", () => {
  it("says the window waits while the event is paused", () => {
    open({
      event: { stage: "Paused", phase: "paused" },
      overview: {
        stopped: true,
        openTurns: 1,
        titlesDueAt: Math.floor(Date.now() / 1000) + 86_400,
      },
    });
    const text = document.body.textContent ?? "";
    expect(text).toContain("The title window waits until you resume.");
    expect(text).not.toContain("have until");
  });

  it("says the window ended once it has passed", () => {
    open({
      overview: {
        stopped: true,
        done: true,
        openTurns: 0,
        titlesDueAt: Math.floor(Date.now() / 1000) - 3_600,
        titlesPassed: true,
      },
    });
    const text = document.body.textContent ?? "";
    expect(text).toContain("The title window ended");
    expect(text).toContain("You can publish.");
    expect(text).not.toContain("have until");
  });

  it("keeps a future deadline for an active stopped queue", () => {
    open({
      overview: {
        stopped: true,
        openTurns: 1,
        titlesDueAt: Math.floor(Date.now() / 1000) + 86_400,
      },
    });
    expect(document.body.textContent ?? "").toContain("Final editors have until");
  });

  // D-126: the server judges the window at the pause clock. A due instant
  // that passes on the wall clock while paused has not ended.
  // scenario: The paused title window reads the server answer
  it("waits on a paused window even after its stored due time", () => {
    open({
      event: { stage: "Paused", phase: "paused", seedRoundOpen: false },
      overview: {
        stopped: true,
        openTurns: 1,
        titlesDueAt: Math.floor(Date.now() / 1000) - 3_600,
        titlesPassed: false,
      },
    });
    const text = document.body.textContent ?? "";
    expect(text).toContain("The title window waits until you resume.");
    expect(text).not.toContain("The title window ended");
    expect(text).not.toContain("You can publish.");
  });

  // D-126: a stopped queue can still hold an open turn after the title window.
  // scenario: The title window ends while an open turn still blocks Publish
  it("does not promise a publish while an open turn remains", () => {
    open({
      overview: {
        stopped: true,
        done: false,
        openTurns: 1,
        titlesDueAt: Math.floor(Date.now() / 1000) - 3_600,
        titlesPassed: true,
      },
    });
    const text = document.body.textContent ?? "";
    expect(text).toContain("The title window ended");
    expect(text).toContain("Publish opens when the last open turn ends.");
    expect(text).not.toContain("You can publish.");
  });
});

// R9 #1: a paused signup has no queue to stop. The pause holds joining, not
// offers, so the page never offers a stop that would skip the queue.
describe("the stop action on the queue page", () => {
  // scenario: A paused signup offers no Stop the queue
  it("hides Stop while joining is paused", () => {
    open({
      event: { stage: "Paused", phase: "paused", seedRoundOpen: true },
      overview: { stopped: false, done: false },
    });
    expect(screen.queryByRole("button", { name: "Stop the queue" })).toBeNull();
  });

  it("offers Stop on a paused queue that has started", () => {
    open({
      event: { stage: "Paused", phase: "paused", seedRoundOpen: false },
      overview: { stopped: false, done: false },
    });
    expect(screen.getByRole("button", { name: "Stop the queue" })).toBeInTheDocument();
  });

  // R9 #4: a paused stop shifts the title deadline with the resume, so the
  // dialog names no absolute time.
  // scenario: The paused stop moves the title deadline with the resume
  it("moves the title deadline with the resume in the paused stop dialog", () => {
    open({
      event: { stage: "Paused", phase: "paused", seedRoundOpen: false },
      overview: { stopped: false, done: false },
    });
    fireEvent.click(screen.getByRole("button", { name: "Stop the queue" }));
    const dialog = screen.getByRole("dialog", { name: "Stop the queue?" });
    expect(dialog).toHaveTextContent("The title deadline moves with the resume.");
    expect(dialog).not.toHaveTextContent(/\d{1,2}:\d{2}/);
  });
});

// D-127: after the reveal the queue is over. The page never advertises a next
// batch, even when an older overview still says the queue runs.
describe("the queue after the reveal", () => {
  it("shows no next batch and the reveal action", () => {
    open({
      event: { stage: "Reveal", phase: "revealed" },
      overview: { done: false, stopped: false, nextWave: 4, nextReleaseAt: 0 },
    });
    const text = document.body.textContent ?? "";
    expect(text).toContain("No batch");
    expect(text).toContain("Queue done · the reveal is published");
    expect(text).toContain("The reveal is published. This queue is complete.");
    expect(text).not.toMatch(/Batch 4/);
    expect(screen.getByRole("button", { name: "Open the reveal" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stop the queue" })).toBeNull();
  });
});
