import { describe, expect, it } from "vitest";
import { reportProblemUrl } from "./report";
import packageInfo from "../package.json";

describe("reportProblemUrl", () => {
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

  it("works without an error code", () => {
    const url = new URL(reportProblemUrl());
    expect(url.searchParams.get("body")).toContain(packageInfo.version);
    expect(url.searchParams.get("title")).not.toContain("undefined");
  });
});
