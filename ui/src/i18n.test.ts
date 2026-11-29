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
    expect(text).toContain("1. In the server, run /swap join.");
    expect(text).toContain(
      "If the bot does not answer within a minute, you can run /swap join again.",
    );
    // Timezone and tracks are two steps, not one.
    expect(text).toContain("2. Set your timezone, for example Europe/Stockholm.");
    expect(text).toContain("3. Set tracks: how many other tracks you can edit, from 1 to 20.");
    expect(text).not.toContain("{minimum}");
    expect(text).toContain("4. Make one track from the starter pack");
    expect(text).toContain(".it, .xm");
    expect(text).toContain("20 MiB");
  });

  // TODO(scenario, after approval): Participant copy names the track format
  it("names the one track format in the join instructions", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20);
    expect(text).toContain("Send every seed and edit as an .it file.");
    expect(text).not.toContain("Allowed formats");
    expect(joinInstructions("UTC", ["mod"], 20)).toContain("as a .mod file.");
    expect(joinInstructions("UTC", [], 20)).not.toContain("Allowed formats");
  });

  it("uses mode-specific copy in async", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Async");
    expect(text).toContain("3. Leave tracks empty. The host sets how many tracks you can claim.");
    expect(text).toContain("opens the queue.");
    expect(text).not.toContain("Set tracks:");
    expect(text).not.toContain("locks the roster, and opens the exchange rounds");
  });
});
