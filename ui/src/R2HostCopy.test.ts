// R2 host review: copy that promised a removed feature or taught a wrong
// rule. Each pattern is a sentence that was false; the views must not carry
// it again. The scan reads the view sources, not a render, so a branch that
// no demo state reaches is covered too.
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { cycleLabel } from "./views/mission/terms";

const root = join(__dirname);

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      return name === "data" ? [] : sources(path);
    }
    return /\.(tsx?|ts)$/.test(name) && !/\.test\./.test(name) ? [path] : [];
  });
}

const files = sources(root).map((path) => ({
  path: path.slice(root.length + 1),
  // Join wrapped JSX text, so a sentence split over lines still matches.
  text: readFileSync(path, "utf8").replace(/\s+/g, " "),
}));

const banned: { finding: string; pattern: RegExp }[] = [
  { finding: "M1 checksum", pattern: /checksum/i },
  { finding: "M1 fingerprint", pattern: /fingerprint of the schedule/i },
  { finding: "M1 schedule record", pattern: /record that the schedule did not change/i },
  { finding: "M2 fill-in at lock", pattern: /joins without one becomes/i },
  { finding: "M2 never moves", pattern: /never moves a track by itself/i },
  {
    finding: "M2 pack to each person",
    pattern: /starter pack<\/Term> to each person who asks to join\./i,
  },
  {
    finding: "M4 late-seed setting",
    pattern: /late-seed policy|late seeds are set in|Claims, batches, late seeds/i,
  },
  { finding: "M5 one-week default", pattern: /default is 1 week/i },
  { finding: "S5 Cap-limited", pattern: /Cap-limited/ },
  { finding: "S6 retention palette", pattern: /"retention"/ },
  { finding: "S6 size preset", pattern: /size preset/i },
  { finding: "S8 soft bounds", pattern: /Soft bounds/ },
  { finding: "S8 group phase", pattern: /group phase/i },
  { finding: "S8 season", pattern: /own season/i },
  { finding: "S8 pool jargon", pattern: /<option>(Track pools|Merge\/re-split)<\/option>/ },
  { finding: "S9 start-event lock", pattern: /settings lock when you start/i },
  { finding: "S10 seed round", pattern: /seed round plus|1 seed and|after the seed round/i },
  { finding: "S10 exchange", pattern: /are exchanges|is an exchange|no exchange rounds/i },
  { finding: "S11 nothing needs you", pattern: /Nothing needs you\. The seed deadline passed/ },
  { finding: "S12 metadata jargon", pattern: /Metadata scrub|A\/B render|20 MB cap|maxMib=\{20\}/ },
];

describe("the queue words (R2 S1)", () => {
  // "Batch" names only the daily release; a track's position is its step.
  it("names a queue track's position as a step, never a batch", () => {
    expect(cycleLabel("Queue", 0)).toBe("Step 1");
    expect(cycleLabel("Classic", 0)).toBe("Round 2");
  });

  it("no view names a track's position as a batch", () => {
    const hits = files
      .filter((file) =>
        /`Batch \$\{Math\.max|"the batch"|every batch|in each batch/.test(file.text),
      )
      .map((file) => file.path);
    expect(hits).toEqual([]);
  });
});

describe("the R2 host review copy", () => {
  for (const { finding, pattern } of banned) {
    it(`no view carries the false copy: ${finding}`, () => {
      const hits = files.filter((file) => pattern.test(file.text)).map((file) => file.path);
      expect(hits).toEqual([]);
    });
  }

  it("the Help page says how joining without a Round 1 track ends (M2)", () => {
    const help = files.find((file) => file.path.endsWith("HelpView.tsx"))!.text;
    expect(help).toMatch(/leaves the event and gets one message/);
    expect(help).toMatch(/unless you turn on auto-skip/);
    expect(help).toMatch(/if the host shares one/);
  });

  it("the extension policy says what is approved at once (S4)", () => {
    const setup = files.find((file) => file.path.endsWith("views/Setup.tsx"))!.text;
    expect(setup).toMatch(
      /A first request of up to 6 hours is approved at once\. Longer or later requests ask you\./,
    );
  });

  it("the close-joining dialog says who must join again (S15)", () => {
    const mission = files.find((file) => file.path.endsWith("MissionControl.tsx"))!.text;
    expect(mission).toMatch(/People who left need you to restore them\./);
  });

  it("setup and privacy copy say that a link shows the host IP (D-121)", () => {
    const hits = files.filter((file) => /sees this computer's IP address/.test(file.text));
    expect(hits.length).toBeGreaterThan(0);
  });

  it("the handover sheet says when to use it (D-121)", () => {
    const handover = files.find((file) => file.path.endsWith("HandoverSheet.tsx"))!.text;
    const runbook = files.find((file) => file.path.endsWith("HostFiles.tsx"))!.text;
    expect(handover).toMatch(/Use this sheet when/);
    expect(runbook).toMatch(/Use the runbook when/);
  });
});
