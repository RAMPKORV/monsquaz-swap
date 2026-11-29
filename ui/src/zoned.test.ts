import { describe, expect, it } from "vitest";
import { formatZonedField, parseZonedField } from "./format";

const ZONE = "Europe/Stockholm";
// 27 Nov 2026 19:35 in Stockholm (CET, UTC+1) is 18:35 UTC.
const NOV_27_1935 = Date.UTC(2026, 10, 27, 18, 35) / 1000;

describe("zoned date and time field", () => {
  it("shows the app format, not a US date", () => {
    expect(formatZonedField(NOV_27_1935, ZONE)).toBe("27 Nov 2026 · 19:35");
  });

  it.each([
    "27 Nov 2026 · 19:35",
    "27 Nov 2026 19:35",
    "27 nov 2026, 19:35",
    "27 November 2026 19:35",
    "2026-11-27 19:35",
    "2026-11-27T19:35",
    "  27 Nov 2026   19:35  ",
  ])("reads %j typed on the keyboard in the event zone", (text) => {
    expect(parseZonedField(text, ZONE)).toEqual({ ok: true, epoch: NOV_27_1935 });
  });

  it("round-trips what it shows", () => {
    const text = formatZonedField(NOV_27_1935, ZONE);
    expect(parseZonedField(text, ZONE)).toEqual({ ok: true, epoch: NOV_27_1935 });
  });

  it.each(["", "tomorrow", "11/27/2026 7:35 PM", "31 Feb 2026 10:00", "27 Nov 2026 24:10", "27 Foo 2026 10:00"])(
    "refuses %j",
    (text) => {
      expect(parseZonedField(text, ZONE)).toEqual({ ok: false, reason: "format" });
    },
  );

  it("uses the event zone, not the computer zone", () => {
    // 19:35 in New York (EST, UTC-5) is 00:35 UTC the next day.
    expect(parseZonedField("27 Nov 2026 19:35", "America/New_York")).toEqual({
      ok: true,
      epoch: Date.UTC(2026, 10, 28, 0, 35) / 1000,
    });
  });

  it("refuses a time that the spring clock change skips", () => {
    // Stockholm moves from 02:00 to 03:00 on 29 Mar 2026.
    expect(parseZonedField("29 Mar 2026 02:30", ZONE)).toEqual({ ok: false, reason: "gap" });
    expect(parseZonedField("29 Mar 2026 03:30", ZONE)).toEqual({
      ok: true,
      epoch: Date.UTC(2026, 2, 29, 1, 30) / 1000,
    });
  });

  it("reads an autumn repeated hour as the first one", () => {
    // Stockholm repeats 02:00-03:00 on 25 Oct 2026; 02:30 CEST is 00:30 UTC.
    expect(parseZonedField("25 Oct 2026 02:30", ZONE)).toEqual({
      ok: true,
      epoch: Date.UTC(2026, 9, 25, 0, 30) / 1000,
    });
  });
});
