import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { PhaseStepper, phaseSteps } from "./PhaseStepper";
import type { EventSummary } from "./types";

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
    expect(phaseSteps(event({ mode: "Async" })).labels).toEqual([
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

  it("stays a plain line with no event", () => {
    const { container } = render(<PhaseStepper event={null} />);
    expect(container.querySelector(".band--flat")).not.toBeNull();
    expect(screen.queryByRole("navigation")).toBeNull();
  });
});
