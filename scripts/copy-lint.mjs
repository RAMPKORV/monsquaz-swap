#!/usr/bin/env node
// Host copy gate: one term per concept. Reads docs/ui/terms.md bans and
// docs/ui/terms-allow.json exceptions. Fails on a hit.
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const termsFile = path.join(root, "docs/ui/terms.md");
const allowFile = path.join(root, "docs/ui/terms-allow.json");

const terms = fs.readFileSync(termsFile, "utf8");
const bans = [];
for (const line of terms.split("\n")) {
  if (!line.startsWith("|")) continue;
  const cells = line.split("|").map((cell) => cell.trim());
  if (cells.length < 4) continue;
  const use = cells[2];
  const banned = cells[3];
  if (!banned || /^-+$/.test(banned) || banned === "Do not use") continue;
  for (const term of banned.split(",")) {
    const clean = term.trim();
    // A "~" term is a plain word: it fails only in copy, so an identifier such
    // as `holder` or `nextWave` stays legal (D-099).
    if (clean) bans.push({ use, term: clean.replace(/^~/, ""), copyOnly: clean.startsWith("~") });
  }
}

const allow = fs.existsSync(allowFile)
  ? JSON.parse(fs.readFileSync(allowFile, "utf8"))
  : {};
const allowed = (file, term) =>
  (allow[`${file}:${term}`]?.expires ?? "") >= new Date().toISOString().slice(0, 10);

const roots = ["ui/src"];
// Host copy built in Rust. Only these files: other crates carry participant copy.
const hostFiles = [
  "src-tauri/src/host.rs",
  "src-tauri/src/host/audit.rs",
  "src-tauri/src/host/decisions.rs",
  "src-tauri/src/host/dto.rs",
  "src-tauri/src/host/mission.rs",
  "src-tauri/src/host/people.rs",
  "src-tauri/src/host/planner.rs",
  "src-tauri/src/host/proxy.rs",
  "src-tauri/src/host/reveal.rs",
  "src-tauri/src/host/setup.rs",
];
const files = hostFiles.filter((file) => fs.existsSync(file));
function walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full);
    else if (/\.(tsx?|jsx?)$/.test(entry.name) && !/\.test\./.test(entry.name)) files.push(full);
  }
}
for (const dir of roots) if (fs.existsSync(dir)) walk(dir);

// Consistency rules that a word ban cannot express. Their plain form is in
// docs/ui/terms.md; the gate keeps the mechanical check here.
const patterns = [
  {
    id: "clock",
    pattern: /\b(?:0?[1-9]|1[0-2]):[0-5]\d[ ]?(?:am|pm)\b/i,
    use: 'the 24-hour time "18:00"',
  },
  {
    id: "step-number",
    pattern: /className="setup-steps__index">0\d</,
    use: 'the step number "1", "2", or "3"',
  },
  {
    id: "rounds-default",
    pattern: /placeholder="Automatic"/,
    use: 'the input hint "Leave empty"',
  },
];

// Copy that MSW-273 replaced. A retired sentence cannot come back, also in the
// participant DMs and the host backup errors that live in Rust.
const retired = [
  {
    id: "paused-deadline",
    pattern: /on hold and moves by the pause/i,
    use: '"Each deadline moves later by the length of the pause."',
  },
  {
    id: "outbox-wait",
    pattern: /wait in the outbox/i,
    use: '"The bot cannot send now. Its messages stay queued."',
  },
  {
    id: "needs-a-call",
    pattern: /Needs a call/i,
    use: '"Needs your decision"',
  },
  {
    id: "waiting-for-a-call",
    pattern: /Waiting for a call/i,
    use: '"Other decisions waiting for you"',
  },
  {
    id: "card-close",
    pattern: /Close this card|Close this alert|Close these alerts/,
    use: '"Dismiss this card."',
  },
  {
    id: "extension-limit",
    pattern: /Extension limit reached/,
    use: '"Extend 6 hours", disabled, with a helper line',
  },
  {
    id: "hole-holder",
    pattern: /has no holder for this track/,
    use: "the three short sentences of MSW-273",
  },
  {
    id: "join-number",
    pattern: /The join asks you for no number/,
    use: '"The /swap join command needs no numbers."',
  },
  {
    id: "reoffer-help",
    pattern: /After cooldown waits for the expiry cooldown/,
    use: "one line per option, option name first",
  },
  {
    id: "away-dates",
    pattern: /must be after Away from/,
    use: '"later than the start date"',
  },
  {
    id: "disk-space",
    pattern: /full\. Free space, then/,
    use: '"Free disk space"',
  },
  {
    id: "seed-ask",
    pattern: /Send your seed here/,
    use: '"Send one track file in this chat"',
  },
  {
    id: "hours-unit",
    pattern: /\b\d+ h\b/,
    use: '"N hours"',
  },
  {
    id: "days-unit",
    pattern: /\bseven days\b/i,
    use: '"7 days"',
  },
  {
    id: "week-unit",
    pattern: /one week ahead|one year ahead/i,
    use: '"1 week ahead"',
  },
  {
    id: "size-decimals",
    pattern: /\b\d+\.0 MB\b/,
    use: '"N MB"',
  },
];

// Participant copy and the host error text live in Rust.
const retiredFiles = [
  ...hostFiles,
  "src-tauri/src/backup_host.rs",
  "crates/swap-engine/src/inbound.rs",
  "crates/swap-engine/src/delivery.rs",
].filter((file) => fs.existsSync(file));

// The interface says "bot key". Discord calls the value a token, and Discord's
// own button is "Reset Token", so those two phrases may appear as written.
// Everything else is host copy: a quoted string or a run of JSX text that
// starts with a capital letter. Lower-case matches are class names, element
// ids, and the engine's error substrings, not copy.
const tokenAllowed = [
  "Discord calls this a token.",
  "Reset Token",
];

function tokenWord(text) {
  let rest = text.replace(/\$\{[^}]*\}/g, " ");
  for (const phrase of tokenAllowed) {
    rest = rest.split(phrase).join(" ");
  }
  return /\btokens?\b/i.test(rest);
}

// D-099: plain words. A "~" term in docs/ui/terms.md fails only in copy (a
// quoted string or JSX text), so identifiers such as `holder`, `nextWave`, and
// `RosterLock` stay legal. The glossary keeps the old words as history.
// Participant and host copy in Rust. A comment or an identifier is not copy.
const plainFiles = [
  ...retiredFiles,
  "crates/swap-engine/src/engine.rs",
  "crates/swap-engine/src/engine/deadlines.rs",
  "crates/swap-engine/src/engine/join.rs",
  "crates/swap-engine/src/engine/outage.rs",
  "crates/swap-engine/src/engine/plan.rs",
  "crates/swap-engine/src/engine/queue.rs",
  "crates/swap-engine/src/engine/reveal.rs",
  "crates/swap-engine/src/engine/rounds.rs",
  "crates/swap-engine/src/engine/setup.rs",
  "crates/swap-engine/src/engine/titles.rs",
  "crates/swap-engine/src/engine/turns.rs",
  "crates/swap-engine/src/leave.rs",
  "crates/swap-engine/src/plan_check.rs",
  "crates/swap-engine/src/cohost_card.rs",
  "crates/swap-engine/src/exports.rs",
  "src-tauri/src/handover_export.rs",
].filter((file) => fs.existsSync(file));

/** The interface copy on one source line: quoted strings and JSX text. */
function interfaceCopy(line) {
  const found = [];
  const quoted =
    /"([^"\\]*(?:\\.[^"\\]*)*)"|'([^'\\]*(?:\\.[^'\\]*)*)'|`([^`\\]*(?:\\.[^`\\]*)*)`/g;
  for (const match of line.matchAll(quoted)) {
    // Keep the code between template parts: "Wave ${n}" still reads as copy.
    const text = (match[1] ?? match[2] ?? match[3] ?? "").trim();
    if (text) found.push(text);
  }
  const jsx = [...line.matchAll(/>([^<>]+)</g)]
    .map((match) => match[1].trim())
    .filter(Boolean);
  found.push(...jsx);
  return found.filter((text) => /[A-Z]/.test(text) && /\s/.test(text));
}

const hits = [];
for (const file of files) {
  const relative = path.relative(root, file);
  const text = fs.readFileSync(file, "utf8");
  text.split("\n").forEach((line, index) => {
    for (const { use, term, copyOnly } of bans) {
      if (copyOnly) continue;
      const pattern = new RegExp(`\\b${term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`, "i");
      if (pattern.test(line) && !allowed(relative, term)) {
        hits.push(`${relative}:${index + 1} "${term}" — use "${use}"`);
      }
    }
    for (const { id, pattern, use } of patterns) {
      if (pattern.test(line)) {
        hits.push(`${relative}:${index + 1} ${id} — use ${use}`);
      }
    }
    for (const copy of interfaceCopy(line)) {
      if (tokenWord(copy)) {
        hits.push(`${relative}:${index + 1} token-word — use "key" in "${copy}"`);
      }
    }
  });
}

// Retired copy: the interface and the Rust participant copy.
const retiredScan = [...files, ...retiredFiles.filter((file) => !files.includes(file))];
for (const file of retiredScan) {
  const relative = path.relative(root, file);
  const text = fs.readFileSync(file, "utf8");
  text.split("\n").forEach((line, index) => {
    for (const { id, pattern, use } of retired) {
      if (pattern.test(line)) {
        hits.push(`${relative}:${index + 1} retired ${id} — use ${use}`);
      }
    }
  });
}

// Plain words (D-099): the interface and the Rust participant copy.
for (const file of new Set([...files, ...plainFiles])) {
  const relative = path.relative(root, file);
  const text = fs.readFileSync(file, "utf8");
  text.split("\n").forEach((line, index) => {
    for (const copy of interfaceCopy(line)) {
      // Code between template parts is not copy: `${release.wave}` is a name.
      const words = copy.replace(/\$\{[^}]*\}/g, " ");
      for (const { use, term, copyOnly } of bans) {
        if (!copyOnly) continue;
        const pattern = new RegExp(`\\b${term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`, "i");
        if (pattern.test(words)) {
          hits.push(`${relative}:${index + 1} plain-word "${term}" — use "${use}" in "${copy}"`);
        }
      }
    }
  });
}

if (hits.length === 0) {
  console.log(
    `copy: pass. ${bans.length} banned terms, ${bans.filter((ban) => ban.copyOnly).length} plain words, ${retired.length} retired strings, ${files.length} files.`,
  );
  process.exit(0);
}
console.error(`copy: fail. ${hits.length} banned terms.`);
for (const hit of hits.slice(0, 40)) console.error(`  ${hit}`);
process.exit(1);
