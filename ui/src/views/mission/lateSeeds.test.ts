import { describe, expect, it } from "vitest";
import { lateSeedCard, lateSeedWait } from "./lateSeeds";

describe("late seed copy", () => {
  // One helper serves the seed card and the publish summary, so the count and
  // the grammar cannot disagree (MSW-207).
  it.each([0, 1, 2])("matches the card and the publish summary for %i", (count) => {
    const card = lateSeedCard(count);
    const wait = lateSeedWait(count);
    if (count === 0) {
      expect(card).toBeNull();
      expect(wait).toBeNull();
      return;
    }
    const countText = `${count} late ${count === 1 ? "seed" : "seeds"}`;
    expect(card).toContain(countText);
    expect(wait).toContain(countText);
    expect(wait).toContain("The reveal cannot publish until you decide.");
  });

  it("uses the singular for one seed", () => {
    expect(lateSeedCard(1)).toBe("Accept or decline 1 late seed before you close the round.");
    expect(lateSeedWait(1)).toBe(
      "1 late seed waits for you. Accept or decline it in mission control. The reveal cannot publish until you decide.",
    );
  });

  it("uses the plural for two seeds", () => {
    expect(lateSeedCard(2)).toBe("Accept or decline 2 late seeds before you close the round.");
    expect(lateSeedWait(2)).toBe(
      "2 late seeds wait for you. Accept or decline each one in mission control. The reveal cannot publish until you decide.",
    );
  });
});
