import { describe, expect, it } from "vitest";
import {
  formatDate,
  formatDay,
  formatInstant,
  formatRelative,
  localZone,
} from "./format";

// 2026-11-27 17:00 UTC is 18:00 in Stockholm (UTC+1 in November).
const friday = Date.UTC(2026, 10, 27, 17, 0) / 1000;

describe("format", () => {
  it("formats an instant in an explicit zone", () => {
    expect(formatInstant(friday, "Europe/Stockholm")).toBe("Fri 27 Nov · 18:00");
    expect(formatInstant(friday, "UTC")).toBe("Fri 27 Nov · 17:00");
  });

  it("formats dates", () => {
    expect(formatDate(friday, "Europe/Stockholm")).toBe("27 Nov 2026");
    expect(formatDay(friday, "Europe/Stockholm")).toBe("27 Nov");
  });

  it("formats relative times", () => {
    expect(formatRelative(friday + 6 * 3600, friday)).toBe("in 6h");
    expect(formatRelative(friday - 42 * 60, friday)).toBe("42 min ago");
    expect(formatRelative(friday + 3 * 86400, friday)).toBe("in 3 d");
    expect(formatRelative(friday + 10, friday)).toBe("now");
  });

  it("reads the local zone", () => {
    expect(localZone()).toMatch(/\w/);
  });
});
