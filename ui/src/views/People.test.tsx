import { describe, expect, it } from "vitest";
import type { EventSummary } from "../types";
import { addPersonRefusal } from "./People";

function event(over: Partial<EventSummary>): EventSummary {
  return {
    id: "evt",
    name: "Mid-event",
    mode: "Classic",
    stage: "Active",
    participants: 3,
    seeded: 3,
    fillIns: 0,
    tracks: 3,
    round: 3,
    exchangeRounds: 10,
    totalRounds: 11,
    ...over,
  } as EventSummary;
}

describe("addPersonRefusal", () => {
  // TODO(scenario): map "Every disabled mid-event control names its reason" after approval.
  it("names the phase that cannot take a new person", () => {
    expect(addPersonRefusal(null)).toBe("There is no event yet.");
    expect(addPersonRefusal(event({ mode: "Async" }))).toContain("late seed");
    expect(addPersonRefusal(event({ stage: "Setup" }))).toBe(
      "Open the join phase first.",
    );
    expect(addPersonRefusal(event({ stage: "Join phase" }))).toBe(
      "Joining is open. People join by sending a seed.",
    );
    expect(addPersonRefusal(event({ stage: "Reveal" }))).toBe(
      "The event is revealed. The participants are fixed.",
    );
  });

  // TODO(scenario): map "A new person joins the rounds that have not opened" after approval.
  it("is open between rounds and closed after the last round", () => {
    expect(addPersonRefusal(event({ round: 3 }))).toBeNull();
    expect(
      addPersonRefusal(event({ round: 11, totalRounds: 11 })),
    ).toBe("No round is left. The event ends after Round 11.");
    expect(addPersonRefusal(event({ stage: "Schedule review", round: 0 }))).toBeNull();
  });
});
