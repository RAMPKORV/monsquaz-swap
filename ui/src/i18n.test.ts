import { describe, expect, it } from "vitest";
import {
  format,
  joinInstructions,
  plural,
} from "./i18n";

describe("i18n", () => {
  it("formats named values", () => {
    expect(format("Hello {name}, {count} files", { name: "Noor", count: 3 })).toBe(
      "Hello Noor, 3 files",
    );
    expect(format("Keep {missing}", {})).toBe("Keep {missing}");
  });

  it("uses the plural rule", () => {
    expect(plural(1, "comment", "comments")).toBe("comment");
    expect(plural(0, "comment", "comments")).toBe("comments");
    expect(plural(2, "comment", "comments")).toBe("comments");
  });

  it("builds the copyable join instructions", () => {
    const text = joinInstructions("Europe/Stockholm", ["it", "xm"], 20);
    expect(text).toContain("1. Run /swap join in the server.");
    expect(text).toContain(
      "If the bot does not answer within a minute, run /swap join again.",
    );
    // D-086: the join command takes no option. The bot asks with buttons.
    // The number is always a maximum, never a promise (D-086).
    expect(text).toContain(
      "2. The bot then asks in your DMs if you want a lower limit. You can edit up to 20 tracks, because each person edits at most as many as the rounds. It then asks for your timezone. Press a button to answer.",
    );
    expect(text).not.toContain("{maximum}");
    expect(text).not.toContain("{minimum}");
    expect(text).not.toMatch(/Set your timezone|option/);
    expect(text).not.toContain("Round 1 is the seed round");
    expect(text).toContain(
      "The swap starts when signups close. Tracks to edit then arrive in your DMs.",
    );
    expect(text).toContain("3. Make one track from the starter pack");
    expect(text).toContain(".it, .xm");
    expect(text).toContain("20 MiB");
  });

  it("drops the blocking warning from the strict options", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Classic", 4);
    expect(text).toContain("You can edit up to 4 tracks");
    expect(text).not.toContain("lower limit");
    expect(text).not.toContain("blocks");
  });

  it("uses mode-specific copy in async", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Async");
    expect(text).toContain("The host sets the number of tracks you claim.");
    expect(text).toContain("The bot then asks in your DMs for your timezone.");
    expect(text).toContain("Tracks to edit then arrive in your DMs.");
    expect(text).not.toMatch(/handoff|roster|queue/);
    expect(text).not.toContain("Choose how many exchange tracks");
    expect(text).not.toContain("locks the roster, and opens the exchange rounds");
  });
});
