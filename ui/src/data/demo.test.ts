/// <reference types="node" />
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { demoHandover, demoHandoverFile, demoMissionControl, type Fixture } from "./demo";
import { demoPause, demoResume, resetDemoEvent } from "./demoStore";
import { nowSecs } from "../format";

const directory = join(__dirname, "fixtures");
const fixtures: Fixture[] = readdirSync(directory)
  .filter((name) => name.endsWith(".json"))
  .map((name) => JSON.parse(readFileSync(join(directory, name), "utf8")));

describe("engine fixtures", () => {
  // scenario: The demo fixtures come from the engine
  it("covers the event phases", () => {
    const states = fixtures.map((fixture) => fixture.state).sort();
    for (const state of [
      "first-run",
      "draft",
      "join-phase",
      "join-empty",
      "join-seeded",
      "join-closed",
      "join-offline",
      "fill-in-assigned",
      "schedule-review",
      "active",
      "dense",
      "queue",
      "reveal-ready",
      "published",
    ]) {
      expect(states).toContain(state);
    }
  });

  it("never plans more exchange rounds than seeds minus one", () => {
    for (const fixture of fixtures) {
      const event = fixture.views.mission.event;
      if (!event) {
        continue;
      }
      expect(event.exchangeRounds, fixture.state).toBeLessThanOrEqual(
        Math.max(0, event.tracks - 1),
      );
      if (event.exchangeRounds > 0) {
        expect(event.totalRounds, fixture.state).toBe(event.exchangeRounds + 1);
      }
    }
  });

  it("keeps every planned matrix free of repeats and own tracks", () => {
    for (const fixture of fixtures) {
      const plan = fixture.views.plan;
      if (!plan?.matrix?.length) {
        continue;
      }
      const seen = new Set<string>();
      for (const track of plan.matrix) {
        for (const cell of track.cells) {
          if (!cell.participantId) {
            continue;
          }
          expect(cell.participantId, `${fixture.state} own track`).not.toBe(track.ownerId);
          const pair = `${track.trackCode}:${cell.participantId}`;
          expect(seen.has(pair), `${fixture.state} repeat ${pair}`).toBe(false);
          seen.add(pair);
        }
      }
    }
  });

  it("keeps participant roles and join dates from the host DTO", () => {
    for (const fixture of fixtures) {
      for (const row of fixture.views.people.rows) {
        expect(["Participant", "Fill-in"], fixture.state).toContain(row.role);
        expect(["Ready", "Paused", "Left", "Removed"], fixture.state).toContain(row.status);
        expect(row.joinedAt, `${fixture.state}: ${row.displayName}`).toBeGreaterThan(0);
        expect(row.handoffsUsed).toBeGreaterThanOrEqual(0);
        expect(row.handoffsUsed).toBeLessThanOrEqual(row.maxHandoffs);
      }
    }
  });

  it("shows six of twelve seeds in the join phase", () => {
    const join = fixtures.find((fixture) => fixture.state === "join-phase");
    expect(join?.views.mission.event).toMatchObject({
      seeded: 6,
      participants: 12,
      phase: "seed-round",
    });
  });

  it("records the current phase for every fixture with an event", () => {
    for (const fixture of fixtures) {
      const event = fixture.views.mission.event;
      if (!event) {
        continue;
      }
      expect(
        [
          "setup",
          "seed-round",
          "seed-complete",
          "exchange-round",
          "between-rounds",
          "rounds-complete",
          "paused",
          "revealed",
        ],
        fixture.state,
      ).toContain(event.phase);
    }
  });

  it("keeps every decision outside the paused window", async () => {
    resetDemoEvent();
    window.history.pushState({}, "", "/?paused=1");
    const mission = await demoMissionControl("default");
    const pausedAt = mission.event?.pausedAt ?? 0;
    expect(pausedAt).toBeGreaterThan(0);
    // The engine holds the clock while paused, so no decision can become due
    // inside the window.
    expect(
      mission.decisions.filter(
        (decision) =>
          decision.dueAt != null && decision.dueAt > pausedAt && decision.dueAt <= nowSecs(),
      ),
    ).toEqual([]);
    expect(mission.decisions.some((decision) => decision.kind === "Deadline")).toBe(false);
  });

  // MSW-113: the engine moves every open deadline by the pause length.
  it("moves open deadlines by the pause length on resume", async () => {
    resetDemoEvent();
    window.history.pushState({}, "", "/");
    const before = await demoMissionControl("default");
    const shiftSecs = 2 * 3600 + 15 * 60;
    resetDemoEvent();
    demoPause(nowSecs());
    demoResume(shiftSecs);
    const after = await demoMissionControl("default");
    expect(after.event?.roundDeadlineAt).toBe((before.event?.roundDeadlineAt ?? 0) + shiftSecs);
    expect(after.event?.seedDeadlineAt).toBe((before.event?.seedDeadlineAt ?? 0) + shiftSecs);
    const deadlineBefore = before.decisions.find((decision) => decision.kind === "Deadline");
    const deadlineAfter = after.decisions.find((decision) => decision.id === deadlineBefore?.id);
    expect(deadlineAfter?.dueAt).toBe((deadlineBefore?.dueAt ?? 0) + shiftSecs);
  });

  // MSW-277: a preview build writes the sheet it shows, not an empty file.
  it("writes the handover sheet as a CSV and as a printable page", async () => {
    const sheet = await demoHandover("default");
    const lines = demoHandoverFile(sheet, "csv").trim().split("\r\n");
    expect(lines).toHaveLength(sheet.rows.length + 1);
    expect(lines[0]).toBe(
      "Turn,Track,Title,Person editing now,Planned person,Status,Fill-in,Deadline,File SHA-256,Versions,Late",
    );
    expect(lines[1]!.split(",")[1]).toBe(sheet.rows[0]!.trackCode);
    const page = demoHandoverFile(sheet, "html");
    expect(page.startsWith("<!doctype html>")).toBe(true);
    expect(page).toContain(sheet.header.eventName);
    expect(page).toContain(`${sheet.header.rows} rows`);
  });

  it("writes a queue sheet with Step rows and the late mark (D-124)", async () => {
    const base = await demoHandover("default");
    const sheet = {
      ...base,
      header: { ...base.header, mode: "Queue" as const },
      rows: [
        {
          round: 1,
          step: null,
          trackCode: "S1",
          title: null,
          holder: "Mira",
          plannedHolder: null,
          status: "submitted" as const,
          fillIn: false,
          deadlineAt: null,
          fileSha256: null,
          versionCount: 1,
        },
        {
          round: 2,
          step: 1,
          trackCode: "S2",
          title: null,
          holder: "Noor",
          plannedHolder: null,
          status: "submitted" as const,
          fillIn: false,
          deadlineAt: null,
          fileSha256: null,
          versionCount: 2,
        },
      ],
      lateCells: [{ round: 2, trackCode: "S2" }],
    };
    const lines = demoHandoverFile(sheet, "csv").trim().split("\r\n");
    expect(lines[0]).toContain("Turn,Track");
    expect(lines[1]!.startsWith("seed,")).toBe(true);
    expect(lines[2]!.startsWith("Step 1,")).toBe(true);
    expect(lines[2]!.endsWith(",yes")).toBe(true);
    expect(demoHandoverFile(sheet, "html")).toContain("<td>Step 1</td>");
  });

  it("uses realistic names", () => {
    for (const fixture of fixtures) {
      const text = JSON.stringify(fixture.views);
      expect(text, fixture.state).not.toMatch(/\buser-\d+\b/);
      expect(text, fixture.state).not.toMatch(/\blorem\b/i);
    }
  });
});
