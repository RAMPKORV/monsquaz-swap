import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { SetupView } from "./Setup";
import { PeopleView } from "./People";
import { demoSetup } from "../data/demo";
import { claimCapSentence } from "../components/claimCap";
import type { EventSummary, PeopleData, PersonRow } from "../types";

// TODO(scenario): map "The host reads one claim cap sentence" after approval.
// MSW-206: Basics, the review row, and the People column read one source.
describe("claim cap copy in the host UI", () => {
  it("uses the same sentence in Basics and the review step", async () => {
    const base = await demoSetup("default");
    const data = {
      ...base,
      event: {
        ...(base.event as EventSummary),
        participants: 10,
        tracks: 20,
        exchangeRounds: 20,
      } as EventSummary,
      draft: {
        ...base.draft,
        mode: "Async" as const,
        asyncClaimsPerParticipant: 2,
        asyncExpectedSongs: 20,
      },
    };
    const expected = claimCapSentence({ cap: 2, people: 10, tracks: 20 });
    expect(expected).toBe(
      "Each person edits at most 2 tracks. The event has 20 tracks, so each track gets about 1 editor.",
    );

    window.history.pushState({}, "", "/?step=0");
    const first = render(
      <SetupView
        data={data}
        timezone="Europe/Stockholm"
        readiness={null}
        onAction={vi.fn()}
        onCreate={vi.fn()}
        onSave={vi.fn()}
      />,
    );
    const pattern = new RegExp(
      expected.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"),
    );
    expect(screen.getByText(pattern)).toBeInTheDocument();
    first.unmount();

    window.history.pushState({}, "", "/?step=review");
    render(
      <SetupView
        data={data}
        timezone="Europe/Stockholm"
        readiness={null}
        onAction={vi.fn()}
        onCreate={vi.fn()}
        onSave={vi.fn()}
      />,
    );
    expect(screen.getAllByText(pattern).length).toBeGreaterThan(0);
  });

  it("states the cap, never a used count, in the People column", () => {
    const row = {
      id: "100",
      displayName: "Noor",
      role: "Participant",
      status: "Ready",
      seedTrack: "SUENNZ",
      timezone: "Europe/Stockholm",
      maxHandoffs: 2,
      handoffsUsed: 3,
      joinedAt: 1_800_000_000,
      deliveryRisk: false,
      away: [],
      expiryStrikes: 0,
      cooldownUntil: null,
      holding: null,
      nudge: { allowed: false, reason: "No turn is due now.", lastAt: null },
    } as PersonRow;
    const event = {
      id: "evt",
      name: "Mid-event",
      mode: "Classic",
      stage: "Active",
      participants: 10,
      seeded: 10,
      fillIns: 0,
      tracks: 20,
      round: 2,
      exchangeRounds: 20,
      totalRounds: 21,
      rounds: 21,
      openSchedule: false,
      handoffPolicy: "Strict",
    } as EventSummary;
    const data: PeopleData = { event, rows: [row] };
    render(
      <PeopleView
        data={data}
        onAction={vi.fn()}
        onSetPaused={vi.fn()}
        onAddAvailability={vi.fn()}
        onRemoveAvailability={vi.fn()}
      />,
    );
    expect(screen.getByText("at most 2")).toBeInTheDocument();
    expect(screen.queryByText(/2 of 2|3 of 2/)).not.toBeInTheDocument();
  });
});
