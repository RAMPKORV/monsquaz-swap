import { describe, expect, it } from "vitest";
import {
  countOf,
  format,
  joinInstructions,
  messages,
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
    // D-086: the join command takes no option and asks for no number. The
    // bot sends the pack and offers Change limit (MSW-251).
    expect(text).toContain(
      "2. The bot then sends your starter pack and says how many tracks you can edit. The /swap join command needs no numbers.",
    );
    expect(text).not.toContain("timezone");
    expect(text).not.toMatch(/\(\d+–20\)/);
    expect(text).not.toContain("{minimum}");
    expect(text).not.toMatch(/Set your timezone|option/);
    expect(text).not.toContain("Round 1 is the seed round");
    expect(text).toContain(
      "The swap starts when the host closes joining. Tracks to edit then arrive in your DMs. At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    );
    expect(text).toContain("3. Make one track from the starter pack");
    expect(text).toContain(".it, .xm");
    expect(text).toContain("20 MB");
    // MSW-284: a second account is not the same person until the host links it.
    expect(text).toContain(
      "A second account counts as you only after the host links it. Ask the host before you join with another account.",
    );
  });

  it("drops the run-it-again advice while the bot is online", () => {
    const online = joinInstructions(
      "Europe/Stockholm",
      ["it"],
      20,
      "Classic",
      0,
      "Strict",
      true,
    );
    expect(online).not.toMatch(/run \/swap join again/i);
    expect(online).not.toMatch(/within a minute/i);
    expect(online).toContain("1. Run /swap join in the server.");
    const offline = joinInstructions("Europe/Stockholm", ["it"], 20);
    expect(offline).toMatch(/run \/swap join again/i);
  });

  it("names no cap and no timezone question in the strict options", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Classic", 4);
    expect(text).toContain("The /swap join command needs no numbers.");
    expect(text).not.toMatch(/\(\d+–20\)/);
    expect(text).not.toContain("timezone");
    expect(text).not.toContain("blocks");
  });

  it("uses mode-specific copy in async", () => {
    const text = joinInstructions("Europe/Stockholm", ["it"], 20, "Async");
    expect(text).toContain("The host sets how many tracks you claim.");
    expect(text).toContain("Press Change timezone in /swap status for quiet hours.");
    expect(text).toContain("Tracks to edit then arrive in your DMs.");
    expect(text).toContain(
      "At the reveal, a DM lists the tracks you edited, and the album appears in the reveal channel.",
    );
    expect(text).not.toMatch(/handoff|roster|queue/);
    expect(text).not.toContain("Choose how many exchange tracks");
    expect(text).not.toContain("locks the roster, and opens the exchange rounds");
  });
});

describe("count copy", () => {
  it("uses one plural helper for every count", () => {
    expect(countOf(1, "late seed")).toBe("1 late seed");
    expect(countOf(2, "late seed")).toBe("2 late seeds");
    expect(countOf(0, "track")).toBe("0 tracks");
    expect(countOf(1, "person", "people")).toBe("1 person");
    expect(countOf(3, "person", "people")).toBe("3 people");
  });

  // The catalog keeps the noun out of the template, so the caller passes the
  // plural form. A hardcoded plural after {count} is the "1 late seeds" bug.
  it("keeps every catalog count plural-safe", () => {
    const counts: Array<[string, string]> = [];
    function walk(prefix: string, value: unknown) {
      if (typeof value === "string") {
        if (value.includes("{count}")) {
          counts.push([prefix, value]);
        }
        return;
      }
      if (value && typeof value === "object") {
        for (const [key, child] of Object.entries(value)) {
          walk(prefix ? `${prefix}.${key}` : key, child);
        }
      }
    }
    walk("", messages);

    expect(counts.length).toBeGreaterThan(0);
    for (const [path, template] of counts) {
      expect(template, `${path} needs a {label} noun`).toContain("{label}");
      expect(template, `${path} hardcodes a plural`).not.toMatch(
        /\{count\} [a-z-]+s\b/,
      );
    }
  });
});
