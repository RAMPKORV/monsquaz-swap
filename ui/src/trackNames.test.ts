import { describe, expect, it } from "vitest";
import { maskNames, trackName, type TrackNames } from "./trackNames";

const names: TrackNames = {
  owners: { S1: "Mira", S2: "Åsa", S3: "Kwame", S4: "James" },
  people: ["Hana"],
  hidden: true,
};

describe("the host track label (D-113, D-124)", () => {
  it("counts rounds in rounds mode and steps in queue mode", () => {
    expect(trackName({ ...names, hidden: false }, "S1", 3)).toBe("Mira's track · Round 3");
    expect(trackName({ ...names, hidden: false, mode: "Queue" }, "S1", 3)).toBe(
      "Mira's track · Step 2",
    );
    expect(trackName(names, "S1", 3)).toBe("a track · Round 3");
  });

  it("masks a bare name as a person, not only a possessive", () => {
    expect(maskNames(names, "Mira sent a seed that was refused")).toBe(
      "A person sent a seed that was refused",
    );
    expect(maskNames(names, "Next round waits on Kwame's track (Hana, late)")).toBe(
      "Next round waits on a track (a person, late)",
    );
    expect(maskNames(names, "Hana missed the deadline for Mira's track")).toBe(
      "A person missed the deadline for a track",
    );
    // A name that ends in s takes the engine's possessive (D-122), and an
    // older "James's track" copy masks too.
    expect(maskNames(names, "James' track waits")).toBe("A track waits");
    expect(maskNames(names, "James's track waits")).toBe("A track waits");
    expect(trackName({ ...names, hidden: false }, "S4")).toBe("James' track");
  });

  it("never masks a name inside a longer word and keeps Unicode names whole", () => {
    // "Åsa" is a whole name; "Mira" is not the start of "Mirabel".
    expect(maskNames(names, "Mirabel and Åsa")).toBe("Mirabel and a person");
    expect(maskNames({ ...names, people: ["Al"] }, "Alan and Al")).toBe("Alan and a person");
  });

  it("leaves every name alone while the switch is off", () => {
    expect(maskNames({ ...names, hidden: false }, "Mira and Hana")).toBe("Mira and Hana");
  });
});
