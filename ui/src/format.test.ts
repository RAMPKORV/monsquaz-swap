import { describe, expect, it } from "vitest";
import {
  formatDate,
  formatDay,
  formatInstant,
  formatRelative,
  formatStamp,
  formatWaiting,
  formatWeekdayDay,
  localZone,
  parseZonedInput,
  roundWords,
  toZonedInput,
} from "./format";

// 2026-11-27 17:00 UTC is 18:00 in Stockholm (UTC+1 in November).
const friday = Date.UTC(2026, 10, 27, 17, 0) / 1000;

describe("format", () => {
  it("writes an audit round as prose, never as a code", () => {
    expect(roundWords("SP6SB8 · Hana (R3)")).toBe("SP6SB8 · Hana (Round 3)");
    expect(roundWords("R01")).toBe("Round 1");
    expect(roundWords("R6 and Round 3")).toBe("Round 6 and Round 3");
    // A track code is not a round.
    expect(roundWords("R3ABC")).toBe("R3ABC");
  });

  it("formats an instant in an explicit zone", () => {
    expect(formatInstant(friday, "Europe/Stockholm")).toBe("Fri 27 Nov · 18:00");
    expect(formatInstant(friday, "UTC")).toBe("Fri 27 Nov · 17:00");
  });

  it("formats dates", () => {
    expect(formatDate(friday, "Europe/Stockholm")).toBe("27 Nov 2026");
    expect(formatDay(friday, "Europe/Stockholm")).toBe("27 Nov");
    expect(formatWeekdayDay(friday, "Europe/Stockholm")).toBe("Fri 27 Nov");
  });

  it("keeps the year on a stamp, so an old backup never reads as recent", () => {
    expect(formatStamp(friday, "Europe/Stockholm")).toBe("27 Nov 2026 · 18:00");
  });

  it("formats relative times", () => {
    expect(formatRelative(friday + 6 * 3600, friday)).toBe("in 6h");
    expect(formatRelative(friday - 42 * 60, friday)).toBe("42 min ago");
    expect(formatRelative(friday + 3 * 86400, friday)).toBe("in 3 d");
    expect(formatRelative(friday + 10, friday)).toBe("now");
  });

  it("carries the direction of a queue time", () => {
    expect(formatWaiting(friday + 4 * 3600, friday)).toBe("due in 4h");
    expect(formatWaiting(friday - 2 * 3600, friday)).toBe("waiting 2h");
    expect(formatWaiting(friday - 42 * 60, friday)).toBe("waiting 42 min");
  });

  it("never rounds a deadline decision up to the next hour", () => {
    // MSW-285: 3h 30m must not read "in 4h" beside the exact instant.
    expect(formatRelative(friday + 3.5 * 3600, friday)).toBe("in 3h 30m");
    expect(formatRelative(friday + 4 * 3600 + 29 * 60, friday)).toBe(
      "in 4h 29m",
    );
  });

  it("reads the local zone", () => {
    expect(localZone()).toMatch(/\w/);
  });
});

describe("localZone", () => {
  it("shows Etc/UTC as UTC", () => {
    const original = process.env.TZ;
    process.env.TZ = "Etc/UTC";
    try {
      expect(localZone()).toBe("UTC");
    } finally {
      process.env.TZ = original;
    }
  });
});

describe("zoned inputs", () => {
  it("parses wall time in the event zone, not the computer zone", () => {
    // The test runner zone is irrelevant: Tokyo is UTC+9, Stockholm UTC+1.
    expect(parseZonedInput("2026-11-27T18:00", "Europe/Stockholm")).toBe(friday);
    expect(parseZonedInput("2026-11-28T02:00", "Asia/Tokyo")).toBe(friday);
    expect(parseZonedInput("2026-11-27T12:00", "America/New_York")).toBe(friday);
    expect(parseZonedInput("not a date", "UTC")).toBeNaN();
  });

  it("ignores the computer zone when the zones differ", () => {
    const original = process.env.TZ;
    process.env.TZ = "Asia/Tokyo";
    try {
      expect(localZone()).toBe("Asia/Tokyo");
      // Tokyo wall time would be 09:00 UTC; the event zone gives 17:00 UTC.
      const naiveTokyo = Date.UTC(2026, 10, 27, 18, 0) / 1000 - 9 * 3600;
      expect(parseZonedInput("2026-11-27T18:00", "Europe/Stockholm")).toBe(
        friday,
      );
      expect(friday).not.toBe(naiveTokyo);
    } finally {
      if (original === undefined) {
        delete process.env.TZ;
      } else {
        process.env.TZ = original;
      }
    }
  });

  it("parses across a daylight saving change", () => {
    // 29 March 2026 03:30 in Stockholm is summer time, UTC+2.
    expect(parseZonedInput("2026-03-29T03:30", "Europe/Stockholm")).toBe(
      Date.UTC(2026, 2, 29, 1, 30) / 1000,
    );
  });

  it("round-trips through the input format", () => {
    expect(toZonedInput(friday, "Europe/Stockholm")).toBe("2026-11-27T18:00");
    expect(parseZonedInput(toZonedInput(friday, "Asia/Kolkata"), "Asia/Kolkata")).toBe(friday);
  });
});
