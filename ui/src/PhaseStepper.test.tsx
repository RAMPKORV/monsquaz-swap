import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { PhaseStepper, phaseSteps } from "./PhaseStepper";
import { lifecycleState, phaseLabel } from "./App";
import type { EventSummary, MissionControl } from "./types";

function event(overrides: Partial<EventSummary>): EventSummary {
  return {
    id: "e",
    name: "Night Shift Vol. 2",
    mode: "Classic",
    stage: "Active",
    participants: 12,
    seeded: 12,
    fillIns: 0,
    tracks: 12,
    round: 3,
    exchangeRounds: 11,
    totalRounds: 12,
    rounds: 12,
    exchangeCap: null,
    claimCap: 11,
    roundDeadlineAt: null,
    phase: "exchange-round",
    nextRound: null,
    seedRoundOpen: false,
    seedDeadlineAt: null,
    lateSeedCount: 0,
    packId: null,
    hasPack: false,
    rotation: "Participants",
    openSchedule: false,
    handoffPolicy: "Strict",
    fillInFlow: "host_appoints",
    fillInWindowHours: 24,
    fillInClaimWindowHours: 6,
    roundWindowHours: 24,
    revealEstimateAt: null,
    ...overrides,
  };
}

describe("phase stepper (D-115)", () => {
  // scenario: The host sees the event phase as labelled steps
  it("labels the four steps and marks the current one", () => {
    render(<PhaseStepper event={event({ stage: "Join phase", phase: "seed-round" })} />);
    const nav = screen.getByRole("navigation", { name: "Event phase" });
    const steps = within(nav).getAllByRole("listitem");
    expect(steps.map((step) => step.textContent?.replace(" (done)", ""))).toEqual([
      "Setup",
      "Round 1 · joining",
      "Rounds",
      "Reveal",
    ]);
    expect(steps[1]).toHaveAttribute("aria-current", "step");
    expect(nav.querySelectorAll("[aria-current]")).toHaveLength(1);
  });

  // D-116: classic keeps Round 1; queue mode has no rounds.
  it("says Joining and Queue in queue mode", () => {
    expect(phaseSteps(event({ mode: "Queue" })).labels).toEqual([
      "Setup",
      "Joining",
      "Queue",
      "Reveal",
    ]);
  });

  it("maps each stage to one step", () => {
    expect(phaseSteps(event({ stage: "Setup", phase: "setup" })).current).toBe(0);
    expect(phaseSteps(event({ stage: "Join phase", phase: "seed-round" })).current).toBe(1);
    expect(phaseSteps(event({ stage: "Active" })).current).toBe(2);
    expect(phaseSteps(event({ stage: "Active", phase: "rounds-complete" })).current).toBe(3);
    expect(phaseSteps(event({ stage: "Reveal", phase: "revealed" })).current).toBe(3);
    expect(
      phaseSteps(event({ stage: "Paused", phase: "paused", seedRoundOpen: true })).current,
    ).toBe(1);
  });

  // R2 S16: no round runs while the host builds the schedule.
  // scenario: The stepper names the schedule step during the schedule review
  it("names the schedule step while the host reviews the schedule", () => {
    const steps = phaseSteps(event({ stage: "Schedule review", phase: "seed-complete" }));
    expect(steps.current).toBe(2);
    expect(steps.labels[2]).toBe("Schedule, then rounds");
    expect(
      phaseSteps(event({ mode: "Queue", stage: "Schedule review", phase: "seed-complete" }))
        .labels[2],
    ).toBe("Start the queue");
    expect(phaseSteps(event({ stage: "Active" })).labels[2]).toBe("Rounds");
  });

  // R4 S1: the queue needs no schedule. R4 S3: the sidebar reads the stepper's words.
  // scenario: The queue stepper has no schedule step
  it("names no schedule step in queue mode, and the sidebar matches the stepper", () => {
    const review = event({ mode: "Queue", stage: "Schedule review", phase: "seed-complete" });
    expect(phaseSteps(review).labels.join(" ")).not.toMatch(/[Ss]chedule/);
    const mission = (summary: ReturnType<typeof event>) =>
      ({ event: summary }) as unknown as Parameters<typeof phaseLabel>[0];
    expect(phaseLabel(mission(review))).toBe("Start queue");
    expect(phaseLabel(mission(event({ mode: "Queue", stage: "Join phase" })))).toBe("Joining");
    expect(phaseLabel(mission(event({ stage: "Join phase" })))).toBe("Round 1");
    expect(phaseLabel(mission(event({ stage: "Schedule review", phase: "seed-complete" })))).toBe(
      "Schedule",
    );
  });

  it("stays a plain line with no event", () => {
    const { container } = render(<PhaseStepper event={null} />);
    expect(container.querySelector(".band--flat")).not.toBeNull();
    expect(screen.queryByRole("navigation")).toBeNull();
  });

  // scenario: Queue mode marks no nav step current during the schedule review
  it("keeps no nav step current in a queue schedule review", () => {
    const states = (summary: EventSummary) =>
      lifecycleState({
        event: summary,
        decisions: [],
        nextAction: null,
      } as unknown as MissionControl);
    const queueReview = states(
      event({ mode: "Queue", stage: "Schedule review", phase: "seed-complete" }),
    );
    // Setup and Participants are done; the Queue page has no Start action,
    // which lives on Mission control, so no item is current (D-124).
    expect(queueReview).toEqual(["done", "done", "next", "next"]);
    // Rounds mode still points at the Schedule step.
    expect(states(event({ stage: "Schedule review", phase: "seed-complete" }))).toEqual([
      "done",
      "done",
      "current",
      "next",
    ]);
  });
});
