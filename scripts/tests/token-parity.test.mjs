// MSW-187: every theme declares the same custom-property names.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  themeTokenDeclarations,
  tokenParityExemptions,
  tokenParityFindings,
} from "../token-parity.mjs";

const matching = `
:root {
  --bg: #0e1110;
  --action: #1de376;
}
[data-theme="light"] {
  --bg: #f3f5f2;
  --action: #1de376;
}
`;

test("the parser reads every theme block and its token lines", () => {
  assert.deepEqual(themeTokenDeclarations(matching, "fixture.css"), [
    { theme: "dark", token: "--bg", file: "fixture.css", line: 3 },
    { theme: "dark", token: "--action", file: "fixture.css", line: 4 },
    { theme: "light", token: "--bg", file: "fixture.css", line: 7 },
    { theme: "light", token: "--action", file: "fixture.css", line: 8 },
  ]);
});

test("the same names in both themes pass", () => {
  assert.deepEqual(tokenParityFindings(themeTokenDeclarations(matching)), []);
});

test("a name in one theme fails and names the token and the theme", () => {
  const css = `:root { --bg: #000; --accent: #f0f; }
[data-theme="light"] { --bg: #fff; }`;
  const findings = tokenParityFindings(themeTokenDeclarations(css, "fixture.css"));
  assert.equal(findings.length, 1);
  assert.equal(findings[0].token, "--accent");
  assert.equal(findings[0].theme, "light");
  assert.equal(
    findings[0].message,
    "fixture.css:1 --accent is missing in the light theme",
  );
});

test("a name only in light is missing in dark", () => {
  const css = `:root { --bg: #000; }
[data-theme="light"] { --bg: #fff; --accent: #f0f; }`;
  const findings = tokenParityFindings(themeTokenDeclarations(css));
  assert.deepEqual(
    findings.map((finding) => [finding.token, finding.theme]),
    [["--accent", "dark"]],
  );
});

test("a dated exemption accepts a one-theme name", () => {
  const css = `:root { --bg: #000; --accent: #f0f; }
[data-theme="light"] { --bg: #fff; }`;
  const exemption = {
    theme: "light",
    date: "2026-11-30",
    expires: "2027-11-30",
    reason: "brand mark, dark only",
    tokens: ["--accent"],
  };
  assert.deepEqual(
    tokenParityFindings(themeTokenDeclarations(css), [exemption], "2026-11-30"),
    [],
  );
});

test("a stale exemption fails when the theme now declares the name", () => {
  const exemption = {
    theme: "light",
    date: "2026-11-30",
    reason: "brand mark, dark only",
    tokens: ["--action"],
  };
  const findings = tokenParityFindings(
    themeTokenDeclarations(matching),
    [exemption],
    "2026-11-30",
  );
  assert.equal(findings.length, 1);
  assert.match(findings[0].message, /--action is exempted from the light theme/);
});

test("a stale exemption fails when no theme declares the name", () => {
  const exemption = {
    theme: "light",
    date: "2026-11-30",
    reason: "removed token",
    tokens: ["--ghost"],
  };
  const findings = tokenParityFindings(
    themeTokenDeclarations(matching),
    [exemption],
    "2026-11-30",
  );
  assert.equal(findings.length, 1);
  assert.match(findings[0].message, /--ghost .* no theme declares it/);
});

test("an expired exemption fails while the name is still missing", () => {
  const css = `:root { --bg: #000; --accent: #f0f; }
[data-theme="light"] { --bg: #fff; }`;
  const exemption = {
    theme: "light",
    date: "2025-01-01",
    expires: "2025-12-31",
    reason: "brand mark, dark only",
    tokens: ["--accent"],
  };
  const findings = tokenParityFindings(
    themeTokenDeclarations(css),
    [exemption],
    "2026-11-30",
  );
  assert.ok(findings.some((finding) => /expired on 2025-12-31/.test(finding.message)));
  assert.ok(findings.some((finding) => /--accent is missing in the light theme/.test(finding.message)));
});

test("a stylesheet with one theme block fails once", () => {
  const findings = tokenParityFindings(
    themeTokenDeclarations(":root { --bg: #000; }"),
  );
  assert.equal(findings.length, 1);
  assert.match(findings[0].message, /no token block declares the light theme/);
});

test("the real stylesheet passes with its exemptions", () => {
  // The split keeps one token source: ui/src/styles/_tokens.scss.
  const css = readFileSync(
    new URL("../../ui/src/styles/_tokens.scss", import.meta.url),
    "utf8",
  );
  const findings = tokenParityFindings(
    themeTokenDeclarations(css, "ui/src/styles/_tokens.scss"),
    tokenParityExemptions,
    "2026-11-30",
  );
  assert.deepEqual(findings, []);
});
