#!/usr/bin/env node
// Playtest coverage report (MSW-195).
//
// Reads the host's playtest notes in Markdown, finds each instrumented
// scenario, and prints what the notes did not cover. It does not read the
// event database and it does not send anything to Discord.
//
// Usage:
//   node scripts/playtest-report.mjs notes/playtest-2026-12.md
//   node scripts/playtest-report.mjs notes/playtest-2026-12.md --json
//   node scripts/playtest-report.mjs --template
//
// A scenario is covered when its section has `Result: PASS` or
// `Result: DIFFERS`, or a checked item `- [x] <scenario>`.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** The eight instrumented scenarios from docs/PLAYTEST.md. */
export const SCENARIOS = [
  {
    id: "skip",
    label: "One pre-claim skip",
    aliases: ["skip"],
  },
  {
    id: "expired",
    label: "One expired offer",
    aliases: ["expired offer", "offer expired", "expiry"],
  },
  {
    id: "extension",
    label: "One extension",
    aliases: ["extension", "extend"],
  },
  {
    id: "late-seed",
    label: "One late seed",
    aliases: ["late seed"],
  },
  {
    id: "fill-in",
    label: "One fill-in",
    aliases: ["fill-in", "fill in"],
  },
  {
    id: "dm-blocked",
    label: "One participant with DMs blocked",
    aliases: ["dms blocked", "blocked dm", "dm blocked", "fallback thread", "dm fallback"],
  },
  {
    id: "lost-dm",
    label: "One lost DM or lost account access",
    aliases: ["lost dm", "lost message", "account access", "password"],
  },
  {
    id: "restore",
    label: "One mid-event backup and restore",
    aliases: ["mid-event restore", "backup and restore", "restore"],
  },
];

const COVERED = new Set(["pass", "differs"]);

/** Remove fenced code blocks so a sample line cannot count as a result. */
function stripFences(text) {
  return text.replace(/```[\s\S]*?```/g, "");
}

/** Match one scenario by a heading, checkbox, or free line. */
export function matchScenario(text) {
  const needle = text.toLowerCase();
  for (const scenario of SCENARIOS) {
    if (scenario.aliases.some((alias) => needle.includes(alias))) {
      return scenario.id;
    }
  }
  return null;
}

/** Parse the notes. Returns one record for each scenario, in order. */
export function parseNotes(text) {
  const results = new Map(
    SCENARIOS.map((scenario) => [
      scenario.id,
      { id: scenario.id, label: scenario.label, status: "missing", seen: false },
    ]),
  );
  let current = null;

  for (const raw of stripFences(text).split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) {
      continue;
    }

    const heading = /^#{2,4}\s+(.*)$/.exec(line);
    if (heading) {
      current = matchScenario(heading[1]);
      if (current) {
        results.get(current).seen = true;
      }
      continue;
    }

    const item = /^[-*]\s+\[([ xX])\]\s*(.*)$/.exec(line);
    if (item) {
      const id = matchScenario(item[2]);
      if (id) {
        current = id;
        results.get(id).seen = true;
        results.get(id).status = item[1] === " " ? "not-run" : "pass";
      }
      continue;
    }

    const result = /^[-*]?\s*(?:result|outcome)\s*:\s*(.*)$/i.exec(line);
    if (result && current) {
      const value = result[1].trim().toLowerCase();
      const record = results.get(current);
      if (value.startsWith("pass") || value.startsWith("ok") || value.startsWith("worked")) {
        record.status = "pass";
      } else if (
        value.startsWith("differ") ||
        value.startsWith("fail") ||
        value.startsWith("broke")
      ) {
        record.status = "differs";
      } else if (value.startsWith("not run") || value.startsWith("todo") || value === "") {
        record.status = "not-run";
      } else {
        record.status = "unclear";
      }
    }
  }

  return SCENARIOS.map((scenario) => results.get(scenario.id));
}

/** Render the human-readable checklist. */
export function renderReport(records, notesPath = "") {
  const lines = [];
  if (notesPath) {
    lines.push(`Notes: ${notesPath}`);
  }
  for (const record of records) {
    const mark =
      record.status === "pass"
        ? "[x]"
        : record.status === "differs"
          ? "[!]"
          : record.status === "unclear"
            ? "[?]"
            : "[ ]";
    lines.push(`${mark} ${record.label} — ${labelFor(record.status)}`);
  }

  const covered = records.filter((record) => COVERED.has(record.status));
  const notCovered = records.filter((record) => !COVERED.has(record.status));
  const differs = records.filter((record) => record.status === "differs");
  const unclear = records.filter((record) => record.status === "unclear");
  lines.push("");
  lines.push(`Covered: ${covered.length} of ${records.length}.`);

  if (notCovered.length > 0) {
    lines.push(`Not covered: ${notCovered.map((record) => record.label).join("; ")}.`);
  }
  if (differs.length > 0) {
    lines.push(
      `Write an issue for each difference: ${differs
        .map((record) => record.label)
        .join("; ")}.`,
    );
  }
  if (unclear.length > 0) {
    lines.push(
      `Check the notes for a Result line: ${unclear
        .map((record) => record.label)
        .join("; ")}.`,
    );
  }
  return lines.join("\n");
}

function labelFor(status) {
  switch (status) {
    case "pass":
      return "PASS";
    case "differs":
      return "DIFFERS - write an issue";
    case "not-run":
      return "not run";
    case "unclear":
      return "result is unclear";
    default:
      return "not covered";
  }
}

/** The Markdown skeleton that the host copies into the notes file. */
export function renderTemplate() {
  const lines = [
    "# Playtest notes",
    "",
    "Event:",
    "Date (UTC):",
    "App version:",
    "Host:",
    "",
    "Use `Result: PASS`, `Result: DIFFERS`, or `Result: NOT RUN`.",
    "Do not paste a bot token, a Discord user ID, or a DM with a participant name.",
    "",
  ];
  SCENARIOS.forEach((scenario, index) => {
    lines.push(`## ${index + 1}. ${scenario.label}`);
    lines.push("Result: NOT RUN");
    lines.push("Expected host screen:");
    lines.push("Expected participant DM:");
    lines.push("What differed:");
    lines.push("Evidence (UTC time, screenshot, audit entry):");
    lines.push("");
  });
  return lines.join("\n");
}

function main(argv) {
  if (argv.includes("--help") || argv.includes("-h")) {
    console.log(
      "Usage: node scripts/playtest-report.mjs <notes.md> [--json]\n" +
        "       node scripts/playtest-report.mjs --template",
    );
    return 0;
  }
  if (argv.includes("--template")) {
    console.log(renderTemplate());
    return 0;
  }

  const notesPath = argv.find((arg) => !arg.startsWith("-"));
  if (!notesPath) {
    console.error("playtest: choose a notes file, or use --template.");
    return 2;
  }

  let text;
  try {
    text = readFileSync(notesPath, "utf8");
  } catch (error) {
    console.error(`playtest: cannot read ${notesPath}: ${error.message}`);
    return 2;
  }

  const records = parseNotes(text);
  if (argv.includes("--json")) {
    console.log(JSON.stringify({ notes: notesPath, scenarios: records }, null, 2));
  } else {
    console.log(renderReport(records, notesPath));
  }

  return records.every((record) => COVERED.has(record.status)) ? 0 : 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
