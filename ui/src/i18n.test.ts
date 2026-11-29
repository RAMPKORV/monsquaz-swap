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
      "If the bot does not answer within a minute, run /swap join again.",
    );
    expect(text).toContain("2. Set timezone");
    expect(text).toContain("from 1 to 20");
    expect(text).not.toContain("{minimum}");
    expect(text).toContain("3. Make one track from the starter pack");
    expect(text).toContain(".it, .xm");
    expect(text).toContain("20 MiB");
  });

  it("uses mode-specific copy in async", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Async");
    expect(text).toContain("the host sets how many tracks you claim.");
    expect(text).toContain("opens the queue.");
    expect(text).not.toContain("Set tracks to");
    expect(text).not.toContain("locks the roster, and opens the exchange rounds");
  });
});
