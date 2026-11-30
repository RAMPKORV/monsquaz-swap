// Playtest wave 3, persona "host" (Nora, 33). Host a real classic event end to
// end through the React UI, act as five participants through the simulator,
// screenshot every host step, and keep the participant feed.
import { writeFileSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test, type Bridge } from "../support";
import { bridgeValue } from "../support";
import {
  act,
  advance,
  eventState,
  shot,
  shotsDir,
  transcript,
  waitAssignment,
} from "../playtest";

const DIR = shotsDir("wave3", "host");
const ACTIVE = ["mira", "jonas", "selma", "theo", "ines"] as const;
const PEOPLE = ACTIVE;
const notes: string[] = [];
let step = 0;

async function snap(page: Page, name: string): Promise<void> {
  step += 1;
  await shot(page, DIR, step, name);
  try {
    const text = await page.locator("body").innerText();
    notes.push(`\n\n===== ${String(step).padStart(2, "0")} ${name} =====\n${text}`);
  } catch {
    notes.push(`\n\n===== ${String(step).padStart(2, "0")} ${name} ===== (no text)`);
  }
}

async function bridgeInvoke(
  bridge: Bridge,
  command: string,
  args: unknown,
): Promise<unknown> {
  return bridgeValue(bridge, "/api/invoke", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ command, args }),
  });
}

async function waitBridge(
  bridge: Bridge,
  check: (s: { participants: number; tracks: number }) => boolean,
): Promise<void> {
  const deadline = Date.now() + 30_000;
  let last = { participants: 0, tracks: 0 };
  while (Date.now() < deadline) {
    last = await eventState(bridge).then((s) => ({
      participants: s.participants,
      tracks: s.tracks,
    }));
    if (check(last)) {
      return;
    }
    await new Promise((done) => setTimeout(done, 50));
  }
  throw new Error(`bridge state stuck at ${JSON.stringify(last)}`);
}

test("Nora hosts a classic chiptune swap from launch to ZIP", async ({
  page,
  bridge,
}) => {
  test.setTimeout(1_200_000);
  page.setDefaultTimeout(30_000);
  try {
    await page.goto(bridge.url);
    await expect(
      page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
    ).toBeVisible();
    await snap(page, "first-launch");

    // The first-run card names the next move; follow it.
    await page.getByRole("button", { name: "Connect the bot" }).click();
    await expect(
      page.getByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeVisible();
    await snap(page, "connect-bot-dialog");

    const token = (await (
      await fetch(`${bridge.url}/api/control/ready`)
    ).json()) as { value: { token: string } };
    await page.locator("#bot-token").fill(token.value.token);
    await page.getByRole("button", { name: "Check key" }).click();
    await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
    await page
      .locator("#bot-guild")
      .selectOption({ label: "Monsquaz Swap Test Guild" });
    await page.locator("#bot-announcement").selectOption("900000000000000011");
    await page.locator("#bot-reveal").selectOption("900000000000000012");
    await snap(page, "bot-key-checked");
    await page.getByRole("button", { name: "Save connection" }).click();
    await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
    await snap(page, "bot-saved");
    await page.getByRole("button", { name: "Done" }).click();

    // Create the classic event. Five people will seed, so five tracks.
    await page.getByRole("button", { name: "1 Setup", exact: true }).click();
    await expect(page.locator("#event-name")).toBeVisible();
    await snap(page, "wizard-basics-empty");
    await page.locator("#event-name").fill("Sunday Chiptune #12");
    await snap(page, "wizard-basics-named");
    await page.getByRole("button", { name: "Continue" }).click();
    await snap(page, "wizard-pack-and-files");
    await page.getByRole("button", { name: "Continue" }).click();
    await snap(page, "wizard-groups");
    await page.getByRole("button", { name: "Continue" }).click();
    await snap(page, "wizard-review");
    await page.getByRole("button", { name: "Create event" }).click();
    await expect(
      page.getByRole("heading", {
        name: "Sunday Chiptune #12",
        exact: true,
      }),
    ).toBeVisible();
    await snap(page, "event-created");

    // Upload the starter pack and open the seed round.
    await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
    await expect(page.getByText(/pack\.zip/)).toBeVisible();
    await snap(page, "starter-pack-uploaded");
    await page.getByRole("button", { name: "Open Round 1" }).click();
    await expect(page.getByText(/Round 1 · Seed round/)).toBeVisible();
    await snap(page, "seed-round-open");

    // Five people join and seed.
    for (const person of ACTIVE) {
      await act(bridge, person, "join");
      await act(bridge, person, "seed");
    }
    await waitBridge(bridge, (s) => s.participants >= 5 && s.tracks >= 5);
    await page.reload();
    await expect(
      page.getByRole("heading", {
        name: "Sunday Chiptune #12",
        exact: true,
      }),
    ).toBeVisible();
    await snap(page, "five-seeds-in");

    // Close the roster.
    const closeJoining = page.getByRole("button", {
      name: "Close joining",
      exact: true,
    });
    if ((await closeJoining.count()) > 0) {
      await closeJoining.first().click();
    } else {
      await page.getByRole("button", { name: "Lock roster", exact: true }).first().click();
    }
    const lockDialog = page.getByRole("dialog");
    const closeLock = lockDialog.getByRole("button", {
      name: /^(Close joining|Close and lock roster|Lock roster)$/,
    });
    await closeLock.first().click();
    // The toast is brief; the state it names is the assertion.
    await expect(page.getByText(/Round 1 complete/)).toBeVisible();
    await snap(page, "roster-locked");

    // Generate and lock the schedule.
    await page.getByRole("button", { name: "Open schedule planner" }).click();
    await expect(
      page.getByRole("heading", { name: "Schedule planner" }),
    ).toBeVisible();
    await snap(page, "planner-empty");
    await page.getByRole("button", { name: "Generate plan" }).click();
    await expect(
      page.getByRole("heading", { name: "Assignment matrix" }),
    ).toBeVisible();
    await snap(page, "planner-generated");
    await page
      .getByRole("button", { name: "Lock schedule", exact: true })
      .first()
      .click();
    await snap(page, "planner-lock-dialog");
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Lock schedule" })
      .click();
    await expect(page.locator(".toast")).toContainText("Schedule locked");
    await snap(page, "planner-locked");
    await page.getByRole("button", { name: /^Mission control/ }).click();
    await expect(
      page.getByRole("button", { name: "Open Round 2" }),
    ).toBeVisible();
    await snap(page, "schedule-locked-mission-control");

    // Round 2: claim, submit, skip. Jonas claims and then misses the deadline.
    await page.getByRole("button", { name: "Open Round 2" }).click();
    await expect(page.locator(".toast")).toContainText("Round 2 opened");
    await snap(page, "round-2-open");
    for (const person of ACTIVE) {
      await act(bridge, person, "claim");
      await waitAssignment(bridge, person, "Claimed");
    }
    for (const person of ["mira", "selma", "ines"]) {
      await act(bridge, person, "submit");
      await waitAssignment(bridge, person, "Submitted");
    }
    await act(bridge, "theo", "skip");
    await waitAssignment(bridge, "theo", "SkippedAfterClaim");
    await page.reload();
    await snap(page, "round-2-three-in-one-skip");

    // Let the round deadline pass.
    await advance(bridge, 25 * 60);
    await new Promise((done) => setTimeout(done, 300));
    await page.reload();
    await expect(
      page.getByRole("button", { name: "Extend 6 hours" }),
    ).toBeVisible({ timeout: 30_000 });
    await snap(page, "deadline-passed");

    // Extend through the deadline card.
    await page.getByRole("button", { name: "Extend 6 hours" }).click();
    await expect(page.locator(".toast")).toContainText("Deadline extended");
    await snap(page, "deadline-extended");

    // Let the extended deadline pass too, then mark the turn missed.
    await advance(bridge, 7 * 60);
    await new Promise((done) => setTimeout(done, 300));
    await page.reload();
    await expect(
      page.getByRole("button", { name: "Mark missed" }),
    ).toBeVisible({ timeout: 30_000 });
    await snap(page, "deadline-passed-again");
    await page.getByRole("button", { name: "Mark missed" }).click();
    await expect(
      page.getByRole("dialog", { name: "Mark the turn missed?" }),
    ).toBeVisible();
    await snap(page, "mark-missed-dialog");
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Mark missed" })
      .click();
    await waitAssignment(bridge, "jonas", "SkippedAfterClaim");
    await snap(page, "turn-marked-missed");

    // The stranded cells must be passed (or filled) before a new round opens.
    for (let guard = 0; guard < 5; guard += 1) {
      await page.reload();
      await expect(
        page.getByRole("heading", { name: "Sunday Chiptune #12", exact: true }),
      ).toBeVisible({ timeout: 30_000 });
      await page.getByRole("button", { name: "Handover sheet" }).waitFor({ state: "visible" });
      const card = page.locator("section.next-call[data-turn]");
      const openNext = page.getByRole("button", { name: "Open Round 3" });
      // Wait until the mission data has rendered either card.
      const settleDeadline = Date.now() + 10_000;
      while (
        (await card.count()) === 0 &&
        (await openNext.count()) === 0 &&
        Date.now() < settleDeadline
      ) {
        await new Promise((done) => setTimeout(done, 100));
      }
      if ((await card.count()) === 0) {
        break;
      }
      const turn = (await card.first().getAttribute("data-turn")) ?? "";
      const [roundText, trackCode] = turn.split(":");
      await snap(page, `fill-in-card-${guard + 1}`);
      const pass = page.getByRole("button", { name: "Pass the track unchanged" });
      const appoint = page.getByRole("button", { name: "Appoint a fill-in" });
      if ((await pass.count()) > 0) {
        await pass.first().click();
      } else if ((await appoint.count()) > 0) {
        await appoint.first().click();
        const dialog = page.getByRole("dialog", { name: "Assign a fill-in" });
        await snap(page, `fill-in-launcher-${guard + 1}`);
        const passUnchanged = dialog.getByRole("button", { name: "Pass unchanged" });
        await passUnchanged.first().click();
        const confirmPass = dialog.getByRole("button", {
          name: "Pass the track unchanged",
        });
        await confirmPass.first().click();
        await new Promise((done) => setTimeout(done, 600));
        const dialogText = await dialog
          .innerText({ timeout: 2_000 })
          .catch(() => "(dialog closed)");
        notes.push(`\n--- pass attempt ${guard + 1} on ${turn}: ${dialogText}`);
        await snap(page, `fill-in-pass-result-${guard + 1}`);
      }
      await new Promise((done) => setTimeout(done, 600));
      await page.reload();
      const still = await page
        .locator(`section.next-call[data-turn="${turn}"]`)
        .count();
      if (still > 0) {
        // The card survived the UI action. Record it and use the command the
        // UI itself calls, so the rest of the journey can continue.
        notes.push(
          `\n!!! the UI pass for ${turn} did not resolve the card; using host_pass_fill_in`,
        );
        try {
          await bridgeInvoke(bridge, "host_pass_fill_in", {
            trackCode,
            roundNo: Number(roundText),
          });
        } catch (error) {
          notes.push(`\n!!! host_pass_fill_in also failed: ${String(error)}`);
          break;
        }
      }
    }
    await page.reload();
    await snap(page, "round-2-resolved");

    // Rounds 3, 4, and 5: everyone works.
    for (const round of [3, 4, 5]) {
      await page.reload();
      const open = page.getByRole("button", { name: `Open Round ${round}` });
      await expect(open).toBeVisible({ timeout: 30_000 });
      if (round === 3) {
        await snap(page, "rounds-complete-next-step");
      }
      await open.click();
      await expect(page.locator(".toast")).toContainText(`Round ${round} opened`);
      await snap(page, `round-${round}-open`);
      for (const person of ACTIVE) {
        await act(bridge, person, "claim");
        await waitAssignment(bridge, person, "Claimed");
        await act(bridge, person, "submit");
        await waitAssignment(bridge, person, "Submitted");
      }
      await page.reload();
      await snap(page, `round-${round}-all-in`);
    }

    // The reveal, with the untitled warning and one host title. The Reveal tab
    // is the host's preview; publishing from there warns about titles.
    await page.reload();
    await expect(
      page.getByRole("button", { name: "Reveal event" }),
    ).toBeVisible({ timeout: 30_000 });
    await snap(page, "all-rounds-done");
    // MSW-254: mission control and the Reveal tab open the one publish dialog.
    await page.getByRole("button", { name: "Reveal event" }).click();
    await expect(
      page.getByRole("dialog", { name: "Publish the reveal?" }),
    ).toBeVisible();
    await snap(page, "reveal-confirm-mission");
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Cancel" })
      .click();
    await page.getByRole("button", { name: "4 Reveal", exact: true }).click();
    await expect(
      page.getByRole("heading", { name: "Reveal show" }),
    ).toBeVisible({ timeout: 30_000 });
    await snap(page, "reveal-preview");

    // The publish dialog warns about titles. The dialog tells the host to
    // choose Show names, but the modal covers that button, so cancel first.
    await page.getByRole("button", { name: "Publish reveal" }).click();
    let publishDialog = page.getByRole("dialog", { name: "Publish the reveal?" });
    await expect(publishDialog).toBeVisible();
    const untitled = publishDialog.getByText(/no title\./);
    if ((await untitled.count()) > 0) {
      await snap(page, "publish-untitled-warning");
      let nameIt = publishDialog.getByRole("button", { name: "Name this track" });
      if ((await nameIt.count()) === 0) {
        await publishDialog.getByRole("button", { name: "Cancel" }).click();
        await page.getByRole("button", { name: "Show names" }).click();
        const showDialog = page.getByRole("dialog", {
          name: "Show names on screen?",
        });
        if ((await showDialog.count()) > 0) {
          await showDialog.getByRole("button", { name: "Show names" }).click();
        }
        await snap(page, "reveal-names-shown");
        await page.getByRole("button", { name: "Publish reveal" }).click();
        publishDialog = page.getByRole("dialog", {
          name: "Publish the reveal?",
        });
        await expect(publishDialog).toBeVisible();
        nameIt = publishDialog.getByRole("button", { name: "Name this track" });
        await snap(page, "publish-untitled-list");
      }
      await nameIt.first().click();
      const titleField = publishDialog.getByLabel(/^Title for track \d+$/);
      await titleField.fill("Chiptune Sunrise");
      await snap(page, "reveal-title-entered");
      await publishDialog.getByRole("button", { name: "Save title" }).click();
      // The named row leaves the warning list; the dialog stays open.
      await expect(titleField).toBeHidden();
      await snap(page, "reveal-title-saved");
      await page.getByRole("button", { name: "Publish reveal" }).click();
    }
    await snap(page, "publish-dialog-again");
    // The title branch already published from the dialog. Publish here only
    // when no untitled track needed a name first.
    const publishOnce = page
      .getByRole("dialog", { name: "Publish the reveal?" })
      .getByRole("button", { name: "Publish reveal" });
    if ((await publishOnce.count()) > 0) {
      await publishOnce.click();
    }
    await expect(page.getByText("Published", { exact: true })).toBeVisible({
      timeout: 30_000,
    });
    await snap(page, "reveal-published");

    // Export the ZIP.
    await page.getByRole("button", { name: "Export ZIP" }).click();
    await expect(page.locator(".toast")).toContainText("Reveal ZIP saved");
    expect(statSync(bridge.exportPath).size).toBeGreaterThan(100);
    expect(readFileSync(bridge.exportPath).subarray(0, 2).toString()).toBe("PK");
    await snap(page, "reveal-zip-exported");

    // The handover sheet.
    await page.getByRole("button", { name: "3 Schedule", exact: true }).click();
    await expect(
      page.getByRole("heading", { name: "Schedule planner" }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Handover sheet" }).click();
    await expect(
      page.getByRole("dialog", { name: "Handover sheet" }),
    ).toBeVisible();
    await snap(page, "handover-sheet");
    await page
      .getByRole("dialog", { name: "Handover sheet" })
      .getByRole("button", { name: "Save CSV" })
      .click();
    await expect(page.locator(".toast")).toContainText("Handover CSV saved");
    await snap(page, "handover-saved");
  } finally {
    writeFileSync(join(DIR, "host-notes.txt"), notes.join("\n"), "utf8");
    await transcript(bridge, PEOPLE, join(DIR, "participant-feed.txt"));
  }
});
