// Wave 1 playtest, persona "Ana" (host-classic): a 41-year-old art teacher who
// owns a 40-member hobby server, has never run a music swap, and whose first
// language is not English. She uses the real React UI and only what the screen
// tells her; participants are driven through the simulator.
//
// This file is test evidence, not product code. Every host step is captured as
// a screenshot plus the text the page showed at that moment.
import { appendFileSync, mkdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import {
  expect,
  test,
  bridgeToken,
  control,
  waitAssignment,
  type Bridge,
} from "../support";
import {
  act,
  advance,
  shot,
  shotsDir,
  state,
  transcript,
  PEOPLE,
  repoRoot,
} from "../playtest";

const ACTIVE = ["mira", "jonas", "selma", "theo", "ines"] as const;
const NOTES = join(repoRoot, "target/playtests/wave1/ana");

let step = 0;

test.setTimeout(900_000);

test("Ana runs her first classic swap", async ({ page, bridge }) => {
  mkdirSync(NOTES, { recursive: true });
  const dir = shotsDir("wave1", "ana");
  const notesPath = join(dir, "notes.txt");
  const log: string[] = [];
  const files: string[] = [];

  async function note(label: string): Promise<void> {
    step += 1;
    // Wait until the view is past its skeleton: every reload renders one.
    await page
      .waitForFunction(() => document.querySelectorAll(".skeleton").length === 0, null, {
        timeout: 15_000,
      })
      .catch(() => undefined);
    await page.waitForTimeout(150);
    const text = await page.evaluate(() => {
      const main = document.querySelector("main") ?? document.body;
      const visible = (node: Element): boolean => {
        const html = node as HTMLElement;
        if (html.hidden) return false;
        const style = window.getComputedStyle(html);
        return style.display !== "none" && style.visibility !== "hidden";
      };
      const body = (main as HTMLElement).innerText.trim();
      const lines: string[] = [];
      const walk = (node: Element) => {
        if (
          node.matches(
            "button,[role=button],a,select,input,textarea,summary",
          ) &&
          visible(node)
        ) {
          const el = node as HTMLElement;
          const tag = el.tagName.toLowerCase();
          const name =
            tag === "input" || tag === "textarea"
              ? `${tag}[${(el as HTMLInputElement).type}] placeholder="${(el as HTMLInputElement).placeholder}" value="${(el as HTMLInputElement).value}"`
              : tag === "select"
                ? `select options=[${Array.from((el as HTMLSelectElement).options)
                    .map((o) => `"${o.text}"`)
                    .join(", ")}] value="${(el as HTMLSelectElement).value}"`
                : `<${tag}> "${(el.innerText ?? el.textContent ?? "").trim()}"`;
          if (name.trim().length > 0) lines.push(name);
        }
        for (const child of Array.from(node.children)) walk(child);
      };
      walk(main);
      return `--- VISIBLE TEXT ---\n${body}\n\n--- CONTROLS ---\n${lines.join("\n")}`;
    });
    files.push(await shot(page, dir, step, label));
    log.push(`\n## ${step}. ${label}\n\n${text}\n`);
    appendFileSync(notesPath, `\n## ${step}. ${label}\n\n${text}\n`, "utf8");
    console.log(`STEP ${step} ${label}`);
  }

  /** Dump every dialog / details block that is open, then close nothing. */
  async function dumpExtra(label: string): Promise<void> {
    const extra = await page.evaluate(() => {
      const blocks = Array.from(
        document.querySelectorAll('[role="dialog"], dialog, .warning, .field-error'),
      );
      return blocks
        .map((b) => (b as HTMLElement).innerText.trim())
        .filter((t) => t.length > 0)
        .join("\n--- DIALOG ---\n");
    });
    log.push(`\n### ${label} (dialogs/errors)\n\n${extra}\n`);
    appendFileSync(
      notesPath,
      `\n### ${label} (dialogs/errors)\n\n${extra}\n`,
      "utf8",
    );
  }

  const token = await bridgeToken(bridge);

  // 1. First launch.
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();
  await note("first-launch");

  // 2. Connect the bot, exactly as the UI says.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await note("settings-before-bot");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 1e6));
  await note("settings-bottom");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 0));

  await page.getByRole("button", { name: "Add bot key" }).click();
  await expect(
    page.getByRole("heading", { name: "Connect the Discord bot" }),
  ).toBeVisible();
  await note("bot-dialog-as-arrived");

  // Open the only help the dialog offers: "How to create a bot key".
  await page.getByText("How to create a bot key").click();
  await note("bot-dialog-help-expanded");

  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Check key" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await note("token-validated");

  await page
    .locator("#bot-guild")
    .selectOption({ label: "Monsquaz Swap Test Guild" });
  await expect(page.locator("#bot-announcement option")).toContainText([
    "announcements",
    "reveal",
    "general",
  ]);
  await note("guild-picked-channels-appear");

  // The one-channel case: pick the same channel for both.
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000011");
  await note("same-channel-both");
  await dumpExtra("same channel for both");
  const saveButton = page.getByRole("button", { name: /Save (connection|for this session)/ });
  const saveDisabled = await saveButton.isDisabled();
  appendFileSync(
    notesPath,
    `\n### same channel: Save disabled = ${saveDisabled}\n`,
    "utf8",
  );

  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await note("channels-corrected");
  await saveButton.click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  await note("connection-saved");

  await page
    .getByRole("button", { name: "Send a test message (optional)" })
    .click();
  await expect(page.getByText("Test message sent to Mira.")).toBeVisible();
  await note("test-dm-sent");
  await page.getByRole("button", { name: "Done" }).click();

  // 3. Create the event as a newcomer would: read every step, change only the
  //    things she can explain to herself.
  await page.getByRole("button", { name: "1 Setup", exact: true }).click();
  await note("wizard-step-1-basics");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 1e6));
  await note("wizard-step-1-bottom");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 0));
  await page.locator("#event-name").fill("Ana's Sunday Swap");
  await note("wizard-step-1-named");
  await page.getByRole("button", { name: "Continue" }).click();
  await note("wizard-step-2-pack-and-files");
  await page.getByRole("button", { name: "Continue" }).click();
  await note("wizard-step-3-groups");
  await page.getByRole("button", { name: "Continue" }).click();
  await note("wizard-step-4-review");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 1e6));
  await note("wizard-step-4-review-bottom");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 0));
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(
    page.getByRole("heading", { name: "Ana's Sunday Swap", exact: true }),
  ).toBeVisible();
  await note("mission-control-new-event");

  // 4. Starter pack, seed round, five seeds, one seedless join.
  await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await note("pack-uploaded");
  await page.getByRole("button", { name: "Open Round 1" }).click();
  await expect(page.getByText(/Round 1 · Seed round/)).toBeVisible();
  await note("seed-round-open");

  for (const user of ACTIVE) {
    await control(bridge, "join", user);
    await control(bridge, "seed", user);
  }
  await control(bridge, "join", "rune");
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    const counts = await state(bridge);
    if (counts.participants === 6 && counts.tracks === 5) break;
    await new Promise((done) => setTimeout(done, 50));
  }
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Ana's Sunday Swap", exact: true }),
  ).toBeVisible();
  await note("six-joined-five-seeded");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 1e6));
  await note("seed-round-bottom");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 0));
  await page.getByRole("button", { name: "2 Participants", exact: true }).click();
  await page.waitForTimeout(400);
  await note("participants-view");
  await page.getByRole("button", { name: "Mission control" }).click();
  await page.waitForTimeout(400);
  await note("back-on-mission-control");

  // 5. Close the seed round, lock the roster, plan and lock the schedule.
  await page
    .getByRole("button", { name: /^(Close joining|Lock roster|Close seed (intake|round) and lock roster)$/ })
    .first()
    .click();
  await note("lock-roster-dialog");
  await dumpExtra("lock roster dialog");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close and lock roster", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText(/Seed (round|intake) closed\./);
  await note("roster-locked");

  await page.getByRole("button", { name: "Open schedule planner" }).click();
  await expect(
    page.getByRole("heading", { name: "Schedule planner" }),
  ).toBeVisible();
  await note("planner-before-generate");
  await page.getByRole("button", { name: "Generate plan" }).click();
  await expect(
    page.getByRole("heading", { name: "Assignment matrix" }),
  ).toBeVisible();
  await note("planner-generated-matrix");
  await page
    .getByRole("button", { name: "Lock schedule", exact: true })
    .first()
    .click();
  await note("lock-schedule-dialog");
  await dumpExtra("lock schedule dialog");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Lock schedule" })
    .click();
  await page.getByRole("button", { name: "Mission control" }).click();
  await note("schedule-locked-mission-control");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 1e6));
  await note("mission-control-bottom");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 0));

  // 6. Run a round: claim, submit, skip, and one missed deadline.
  await page.getByRole("button", { name: "Open Round 2" }).click();
  await expect(page.locator(".toast")).toContainText("Round 2 opened");
  await note("round-2-opened");

  const claimed: Record<string, string> = {};
  for (const user of ACTIVE) {
    await control(bridge, "claim", user);
    const assignment = await waitAssignment(bridge, user, "Claimed");
    claimed[user] = assignment.trackCode ?? "";
  }
  await page.reload();
  await note("round-2-all-claimed");

  await control(bridge, "submit", "mira");
  await waitAssignment(bridge, "mira", "Submitted");
  await control(bridge, "submit", "selma");
  await waitAssignment(bridge, "selma", "Submitted");
  await control(bridge, "submit", "ines");
  await waitAssignment(bridge, "ines", "Submitted");
  await control(bridge, "skip", "theo");
  await waitAssignment(bridge, "theo", "SkippedAfterClaim");
  await page.reload();
  await note("round-2-three-submitted-one-skipped-one-idle");

  // jonas keeps his claimed track and misses the round deadline.
  await advance(bridge, 26 * 60);
  await page.reload();
  await page
    .getByRole("button", { name: "Mark missed" })
    .first()
    .waitFor({ state: "visible", timeout: 15_000 });
  await note("deadline-passed-queue");
  await dumpExtra("deadline decision copy");

  // Read the choice, then extend once (the gentler option).
  const extend = page.getByRole("button", { name: "Extend 6 hours" });
  if (await extend.count()) {
    await extend.first().click();
    await page.waitForTimeout(400);
    await page.reload();
    await note("after-extend-six-hours");
  }

  // jonas still misses it: mark the turn missed for real.
  await advance(bridge, 8 * 60);
  await page.reload();
  const markMissed = page.getByRole("button", { name: "Mark missed" });
  let marked = false;
  try {
    await markMissed.first().waitFor({ state: "visible", timeout: 15_000 });
    marked = true;
  } catch {
    appendFileSync(
      notesPath,
      "\nAfter the extension, no Deadline item appeared again.\n",
      "utf8",
    );
  }
  if (marked) {
    await note("deadline-passed-again");
    await markMissed.first().click();
    await note("mark-missed-confirm-dialog");
    await dumpExtra("mark missed dialog");
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Mark missed" })
      .click();
    await page.waitForTimeout(500);
    await page.reload();
    await note("turn-marked-missed");
  }

  // The skipped track needs a fill-in. The host must pick, not the app.
  const appoint = page.getByRole("button", { name: "Appoint a fill-in" });
  try {
    await appoint.first().waitFor({ state: "visible", timeout: 10_000 });
  } catch {
    appendFileSync(notesPath, "\nNO fill-in item appeared in the queue.\n", "utf8");
  }
  if (await appoint.count()) {
    await appoint.first().click();
    await note("fill-in-dialog");
    const fillInDialog = page.getByRole("dialog", { name: "Assign a fill-in" });
    await expect(fillInDialog).toBeVisible();
    const offer = fillInDialog.getByRole("button", { name: /^Offer to / });
    await expect(offer).toBeEnabled();
    const offeredName =
      (await offer.textContent())?.replace(/^Offer to\s+/, "").trim() ?? "";
    appendFileSync(notesPath, `\n(fill-in offered to: ${offeredName})\n`, "utf8");
    await offer.click();
    await page.waitForTimeout(400);
    await note("fill-in-offered");
    const fillIn = offeredName.toLowerCase();
    if ((PEOPLE as readonly string[]).includes(fillIn)) {
      await control(bridge, "claim", fillIn);
      await waitAssignment(bridge, fillIn, "Claimed");
      await control(bridge, "submit", fillIn);
      await waitAssignment(bridge, fillIn, "Submitted");
    }
    await page.reload();
    await note("fill-in-submitted");
  } else {
    appendFileSync(notesPath, "\nNO fill-in item appeared in the queue.\n", "utf8");
  }

  // Rounds 3 to 5: everyone works, so the album is complete.
  for (const round of [3, 4, 5]) {
    await page.reload();
    const open = page.getByRole("button", { name: `Open Round ${round}` });
    let available = true;
    try {
      await open.first().waitFor({ state: "visible", timeout: 15_000 });
    } catch {
      available = false;
    }
    if (!available) {
      appendFileSync(
        notesPath,
        `\nNO "Open Round ${round}" button on mission control.\n`,
        "utf8",
      );
      await note(`round-${round}-cannot-open`);
      break;
    }
    await open.click();
    await page.waitForTimeout(400);
    if (round === 3) await note("round-3-opened");
    for (const user of ACTIVE) {
      await control(bridge, "claim", user);
      await waitAssignment(bridge, user, "Claimed");
      await control(bridge, "submit", user);
      await waitAssignment(bridge, user, "Submitted");
    }
    await page.reload();
    if (round === 3) await note("round-3-done");
  }

  // 7. Reveal: title, comment, publish, export.
  await page.getByRole("button", { name: "4 Reveal", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  await note("reveal-preview-as-opened");

  // The show opens with names hidden, so the host tools are hidden too.
  const showNames = page.getByRole("button", { name: "Show names" });
  if (await showNames.count()) {
    await showNames.click();
    await note("reveal-show-names-dialog");
    await dumpExtra("show names dialog");
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Show names" })
      .click();
    await page.waitForTimeout(500);
    await note("reveal-names-visible-host-tools");
  }

  const titleInput = page.locator("#reveal-title");
  if (await titleInput.count()) {
    await titleInput.fill("Sunday Night Draft");
    await page.getByRole("button", { name: "Save title" }).click();
    await page.waitForTimeout(300);
    await note("reveal-title-saved");
  }

  const commentBody = page.locator("#reveal-comment");
  if (await commentBody.count()) {
    await commentBody.fill("This one made me cry a little. Thank you.");
    const author = page.locator("#comment-author");
    const options = await author.locator("option").count();
    appendFileSync(notesPath, `\ncomment author options: ${options}\n`, "utf8");
    const firstPerson = await author
      .locator("option")
      .nth(1)
      .getAttribute("value");
    if (firstPerson) await author.selectOption(firstPerson);
    await page.getByRole("button", { name: "Add comment" }).click();
    await page.waitForTimeout(300);
    await note("reveal-comment-added");
  } else {
    const ids = await page.evaluate(() =>
      Array.from(document.querySelectorAll("input,textarea,select")).map(
        (e) => e.id,
      ),
    );
    appendFileSync(
      notesPath,
      `\nno #reveal-comment-body. Inputs: ${ids.join(", ")}\n`,
      "utf8",
    );
  }

  const publishButton = page.getByRole("button", { name: "Publish reveal" });
  if (await publishButton.isEnabled()) {
    await publishButton.click();
    await note("publish-confirm-dialog");
    await dumpExtra("publish dialog");
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Publish reveal" })
      .click();
    await page.waitForTimeout(800);
    await note("reveal-published");
  } else {
    // Round 3 could not open, so the reveal keeps its blocker. Record it.
    await note("publish-blocked");
    await dumpExtra("publish blockers");
  }
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 1e6));
  await note("reveal-published-bottom");
  await page.evaluate(() => document.querySelector(".content")?.scrollTo(0, 0));

  const zipBefore = (() => {
    try {
      return statSync(bridge.exportPath).size;
    } catch {
      return 0;
    }
  })();
  await page.getByRole("button", { name: "Export ZIP" }).click();
  await page.waitForTimeout(800);
  await note("zip-exported");
  let zipSize = 0;
  try {
    zipSize = statSync(bridge.exportPath).size;
    const zip = readFileSync(bridge.exportPath);
    expect(zip.subarray(0, 2).toString()).toBe("PK");
  } catch {
    appendFileSync(notesPath, "\nZIP was not written.\n", "utf8");
  }
  appendFileSync(
    notesPath,
    `\nzip before=${zipBefore} after=${zipSize}\n`,
    "utf8",
  );

  // 8. Every participant's feed, exactly as delivered.
  await transcript(
    bridge,
    [...PEOPLE],
    join(dir, "participant-feed.txt"),
  );
  appendFileSync(
    notesPath,
    `\nscreenshots:\n${files.map((f) => `- ${f}`).join("\n")}\n`,
    "utf8",
  );
});
