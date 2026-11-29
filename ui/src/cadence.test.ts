import { describe, expect, it } from "vitest";
import { defaultCadence } from "./views/Setup";

describe("defaultCadence", () => {
  // The same values as swap-core default_cadence (groups.rs).
  it.each([
    [1, 1],
    [2, 1],
    [8, 2],
    [11, 3],
    [20, 5],
    [30, 8],
  ])("rotates %i rounds every %i", (rounds, cadence) => {
    expect(defaultCadence(rounds)).toBe(cadence);
  });
});
