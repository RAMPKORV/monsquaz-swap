import { describe, expect, it } from "vitest";
import {
  format,
  formatDateTime,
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

  it("formats dates in an explicit timezone", () => {
    const value = formatDateTime(1_735_689_600, "Europe/Stockholm", {
      dateStyle: "medium",
      timeStyle: "short",
    });
    expect(value).toContain("2025");
  });

  // scenario: The join DM adapts to the pack type
  it("builds the copyable join instructions for each pack type", () => {
    const text = joinInstructions("Europe/Stockholm", ["it", "xm"], 20);
    expect(text).toContain("1. In the server, run /swap join.");
    expect(text).toContain("2. Choose your timezone");
    expect(text).toContain("3. Make one track from the host pack");
    expect(text).toContain(".it, .xm");
    expect(text).toContain("20 MiB");
    expect(text).toContain("1 to 40");

    const samples = joinInstructions(
      "Europe/Stockholm",
      ["it"],
      20,
      "Classic",
      "samples_only",
    );
    expect(samples).toContain("with the host samples");
    const reference = joinInstructions(
      "Europe/Stockholm",
      ["it"],
      20,
      "Classic",
      "reference_track",
    );
    expect(reference).toContain("in the style of the host reference track");
    const none = joinInstructions("Europe/Stockholm", ["it"], 20, "Classic", "none");
    expect(none).toContain("3. Make one track and send it to the bot");
    expect(none).not.toContain("host pack");
    expect(none).toContain("in a direct message before the seed deadline");
    const asyncCopy = joinInstructions(
      "Europe/Stockholm",
      ["it"],
      20,
      "Async",
      "none",
    );
    expect(asyncCopy).toContain("in a direct message before the host closes seed intake");
    expect(asyncCopy).not.toContain("Round 1");

    const optional = joinInstructions(
      "Europe/Stockholm",
      ["it"],
      20,
      "Classic",
      "template_samples",
      false,
    );
    expect(optional).toContain("3. Make one track and send it to the bot");
    expect(optional).not.toContain("host pack");
  });
});
