/// <reference types="node" />
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { demoHandover, demoHandoverFile, type Fixture } from "./demo";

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
      "async",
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
          expect(cell.participantId, `${fixture.state} own track`).not.toBe(
            track.ownerId,
          );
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
        expect(
          ["Ready", "Paused", "Left", "Removed"],
          fixture.state,
        ).toContain(row.status);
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

  // MSW-277: a preview build writes the sheet it shows, not an empty file.
  it("writes the handover sheet as a CSV and as a printable page", async () => {
    const sheet = await demoHandover("default");
    const lines = demoHandoverFile(sheet, "csv").trim().split("\r\n");
    expect(lines).toHaveLength(sheet.rows.length + 1);
    expect(lines[0]).toBe(
      "Round,Track,Title,Person editing now,Planned person,Status,Fill-in,Deadline,File SHA-256,Versions",
    );
    expect(lines[1]!.split(",")[1]).toBe(sheet.rows[0]!.trackCode);
    const page = demoHandoverFile(sheet, "html");
    expect(page.startsWith("<!doctype html>")).toBe(true);
    expect(page).toContain(sheet.header.eventName);
    expect(page).toContain(`${sheet.header.rows} rows`);
  });

  it("uses realistic names", () => {
    for (const fixture of fixtures) {
      const text = JSON.stringify(fixture.views);
      expect(text, fixture.state).not.toMatch(/\buser-\d+\b/);
      expect(text, fixture.state).not.toMatch(/\blorem\b/i);
    }
  });
});
