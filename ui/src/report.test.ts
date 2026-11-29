import { describe, expect, it } from "vitest";
import { reportProblemUrl } from "./report";
import packageInfo from "../package.json";

const notCodes = [
  "MSW-DATA-002: /home/ada/.local/share",
  "token=abc",
  "msw-ui-002",
  "Ada Lovelace",
];

describe("reportProblemUrl", () => {
  // scenario: Report the problem sends only the error code and the app version
  it("prefills only the error code and the app version", () => {
    const url = new URL(reportProblemUrl("MSW-UI-002"));
    expect(`${url.origin}${url.pathname}`).toBe(
      "https://github.com/RAMPKORV/monsquaz-swap/issues/new",
    );
    expect([...url.searchParams.keys()].sort()).toEqual(["body", "title"]);
    const body = url.searchParams.get("body") ?? "";
    expect(url.searchParams.get("title")).toContain("MSW-UI-002");
    expect(body).toContain("MSW-UI-002");
    expect(body).toContain(packageInfo.version);
    expect(body).not.toMatch(/\/home|\\Users|token/i);
  });

  // scenario: Report the problem sends only the error code and the app version
  it.each(["MSW-UI-002", "MSW-DATA-001"])("keeps a valid code: %s", (code) => {
    const url = new URL(reportProblemUrl(code));
    const body = url.searchParams.get("body") ?? "";
    const lines = body.split("\n").filter(Boolean);
    expect(lines).toEqual([
      `Error code: ${code}`,
      `App version: ${packageInfo.version}`,
      "What did you do before the problem?",
    ]);
  });

  // scenario: Report the problem sends only the error code and the app version
  it.each(notCodes)("omits a value that is not an error code: %s", (value) => {
    const url = decodeURIComponent(reportProblemUrl(value));
    expect(url).not.toContain(value);
    expect(url).not.toContain("Error code");
    expect(url).toContain(packageInfo.version);
  });

  it("works without an error code", () => {
    const url = new URL(reportProblemUrl());
    expect(url.searchParams.get("body")).toContain(packageInfo.version);
    expect(url.searchParams.get("title")).not.toContain("undefined");
  });
});
