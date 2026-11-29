import { describe, expect, it } from "vitest";
import { timezoneOptions } from "./Settings";

describe("timezoneOptions", () => {
  // TODO(first-launch) map after Gherkin approval: A new install uses the time zone of the computer
  it("offers every zone and keeps the saved zone", () => {
    expect(timezoneOptions("Asia/Kolkata")).toContain("Asia/Kolkata");
    expect(timezoneOptions("Pacific/Auckland")).toContain("Pacific/Auckland");
    expect(timezoneOptions("Etc/UTC")).toContain("Etc/UTC");
    const options = timezoneOptions("UTC");
    expect(new Set(options).size).toBe(options.length);
  });
});
