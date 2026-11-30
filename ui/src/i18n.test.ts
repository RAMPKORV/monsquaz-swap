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
      "If the bot does not answer within a minute, you can run /swap join again.",
    );
    // D-086: the join command takes no option. The bot asks with buttons.
    expect(text).toContain(
      "2. The bot then asks in your DMs for your claim cap (1–20), the number of tracks you will edit, and your timezone. Press a button to answer.",
    );
    expect(text).not.toContain("{minimum}");
    expect(text).not.toMatch(/Set your timezone|option/);
    expect(text).not.toContain("Round 1 is the seed round");
    expect(text).toContain(
      "The swap starts when the host closes joining. Tracks to edit then arrive in your DMs. At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    );
    expect(text).toContain("3. Make one track from the starter pack");
    expect(text).toContain(".it, .xm");
    expect(text).toContain("20 MiB");
  });

  it("drops the blocking warning from the strict options", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Classic", 4);
    expect(text).toContain("your claim cap (4–20), the number of tracks you will edit, and your timezone");
    expect(text).not.toContain("blocks");
  });

  it("uses mode-specific copy in async", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Async");
    expect(text).toContain("The host sets the number of tracks you claim.");
    expect(text).toContain("The bot then asks in your DMs for your timezone.");
    expect(text).toContain("Tracks to edit then arrive in your DMs.");
    expect(text).toContain(
      "At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    );
    expect(text).not.toMatch(/handoff|roster|queue/);
    expect(text).not.toContain("Choose how many exchange tracks");
    expect(text).not.toContain("locks the roster, and opens the exchange rounds");
  });
});
