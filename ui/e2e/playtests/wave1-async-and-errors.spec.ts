// Wave 1 playtest: async mode as an impatient first-time host, plus the ugly
// paths. Drives the real React UI and the Discord simulator, takes a shot of
// every host step, and keeps the participant feed.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  expect,
  test,
  bridgeToken,
  waitAssignment,
  waitEvent,
} from "../support";
import type { Bridge } from "../support";
import {
  act,
  advance,
  dms,
  PEOPLE,
  shot,
  shotsDir,
  state,
  transcript,
} from "../playtest";

test.setTimeout(900_000);

const dir = shotsDir("wave1", "async-and-errors");
const notes: string[] = [];

function note(label: string, text: string): void {
  notes.push(`## ${label}\n\n${text}\n`);
}

async function read(page: import("@playwright/test").Page, label: string) {
  note(label, await page.locator("body").innerText());
}

/** Submit with a chosen filename, so the intake validator sees the extension. */
async function submitAs(
  bridge: Bridge,
  user: string,
  fileName: string,
): Promise<void> {
  const response = await fetch(`${bridge.url}/api/control/participant`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user, action: "submit", file_name: fileName }),
  });
  const body = (await response.json()) as { error?: string };
  if (!response.ok) {
    note(`submit ${user} ${fileName} refused by bridge`, body.error ?? "?");
  }
}

async function waiter(bridge: Bridge, people: number, tracks: number) {
  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline) {
    const counts = await state(bridge);
    if (counts.participants === people && counts.tracks === tracks) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error("the async roster did not become ready");
}

test("async queue, expiry, pause, late seed, refused file, reveal and ZIP", async ({
  page,
  bridge,
}) => {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();
  await shot(page, dir, 1, "first-run");
  await read(page, "first run");

  // --- Connect the bot -------------------------------------------------
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Add bot token" }).click();
  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Validate token" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await page
    .locator("#bot-guild")
    .selectOption({ label: "Monsquaz Swap Test Guild" });
  await expect(page.locator("#bot-announcement option")).toHaveCount(3);
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await page.getByRole("button", { name: "Save connection" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  await shot(page, dir, 2, "settings-bot-connected");
  await read(page, "settings after connect");
  await page.getByRole("button", { name: "Done" }).click();

  // --- Create the async event -----------------------------------------
  await page.getByRole("button", { name: "1 Setup", exact: true }).click();
  await page.locator("#event-name").fill("Sunday Slow Swap");
  await page.getByRole("radio", { name: /Async/ }).click();
  await shot(page, dir, 3, "setup-basics-async-mode");
  await page.locator("#async-settings").scrollIntoViewIfNeeded();
  await shot(page, dir, 4, "setup-async-fields-defaults");
  await read(page, "setup async fields defaults");

  await page.locator("#async-songs").fill("4");
  await page.locator("#async-claims").fill("2");
  await page.locator("#async-release").fill("19:00");
  await page.getByRole("switch", { name: "Accept late seeds" }).click();
  await page.locator("#async-expiry-protection").selectOption("host_review");
  await shot(page, dir, 5, "setup-async-fields-filled");
  await read(page, "setup async fields filled");

  await page.getByRole("button", { name: "Continue" }).click();
  await shot(page, dir, 6, "setup-files");
  await page.getByRole("button", { name: "Continue" }).click();
  await shot(page, dir, 7, "setup-queue-step");
  await page.getByRole("button", { name: "Continue" }).click();
  await shot(page, dir, 8, "setup-review");
  await read(page, "setup review");
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(
    page.getByRole("heading", { name: "Sunday Slow Swap", exact: true }),
  ).toBeVisible();
  await shot(page, dir, 9, "event-created");

  // --- Seed intake -----------------------------------------------------
  await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await shot(page, dir, 10, "pack-uploaded");
  await page.getByRole("button", { name: "Open seed intake" }).click();
  await expect(page.getByText("Open", { exact: true })).toBeVisible();
  for (const user of PEOPLE.slice(0, 4)) {
    await act(bridge, user, "join");
    await act(bridge, user, "seed");
  }
  await waiter(bridge, 4, 4);
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Sunday Slow Swap", exact: true }),
  ).toBeVisible();
  await shot(page, dir, 11, "seed-intake-four-seeds");
  await read(page, "seed intake with four seeds");

  await page
    .getByRole("button", { name: /^(Lock roster|Close seed (intake|round) and lock roster)$/ })
    .first()
    .click();
  await shot(page, dir, 12, "lock-roster-dialog");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close and lock roster", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText(/Seed (round|intake) closed\./);
  await shot(page, dir, 13, "roster-locked");
  await page.getByRole("button", { name: "Start async queue" }).click();
  await waitEvent(bridge, "Active");
  await page.reload();
  await expect(page.getByRole("heading", { name: "Async queue" })).toBeVisible();
  await shot(page, dir, 14, "async-queue-active");
  await read(page, "async queue active");

  // --- Theo pauses before the first wave -------------------------------
  await act(bridge, "theo", "pause");
  await page.reload();
  await shot(page, dir, 15, "theo-paused");
  await read(page, "after theo paused");

  // --- Wave 1 ----------------------------------------------------------
  await page.getByRole("button", { name: "Send offers now" }).click();
  await expect(page.locator(".toast")).toContainText("Wave dispatched");
  await page.reload();
  await shot(page, dir, 16, "wave-1-dispatched");
  await read(page, "wave 1");
  await transcript(bridge, PEOPLE, join(dir, "feed-after-wave-1.txt"));

  // mira and jonas work. selma sits on her offer.
  for (const user of ["mira", "jonas"]) {
    await waitAssignment(bridge, user, "Offered");
    await act(bridge, user, "claim");
    await waitAssignment(bridge, user, "Claimed");
    await act(bridge, user, "submit");
    await waitAssignment(bridge, user, "Submitted");
  }

  // --- Expiry: selma never claims her wave-1 offer ---------------------
  await advance(bridge, 25 * 60);
  await page.waitForTimeout(600);
  await page.reload();
  // The first waiting card is open; when a wave card comes first, open the
  // expiry card before its four choices show.
  const expiryCard = page
    .getByRole("button", { name: /did not claim track/ })
    .first();
  if (await expiryCard.isVisible().catch(() => false)) {
    await expiryCard.click();
  }
  await shot(page, dir, 17, "expired-offer-decision");
  await read(page, "expired offer");
  await transcript(bridge, PEOPLE, join(dir, "feed-after-expiry.txt"));
  // The four choices sit on the card; read them, then choose the cooldown.
  await shot(page, dir, 18, "expiry-choices");
  await read(page, "expiry choices");
  await page.getByRole("button", { name: "Pause selma 24 h" }).click();
  await page.waitForTimeout(400);
  await page.reload();
  await shot(page, dir, 19, "expiry-decided");
  await read(page, "after expiry decided");

  // --- Wave 2 ----------------------------------------------------------
  await page.reload();
  await page.getByRole("button", { name: "Send offers now" }).click();
  await expect(page.locator(".toast")).toContainText("Wave dispatched");
  await page.reload();
  await shot(page, dir, 20, "wave-2-dispatched");
  await read(page, "wave 2");

  // mira takes a second track, then is at the cap. jonas takes his second.
  for (const user of ["mira", "jonas"]) {
    await waitAssignment(bridge, user, "Offered");
    await act(bridge, user, "claim");
    await waitAssignment(bridge, user, "Claimed");
    await act(bridge, user, "submit");
    await waitAssignment(bridge, user, "Submitted");
  }
  await page.reload();
  await shot(page, dir, 21, "mira-at-claim-cap");
  await read(page, "mira at cap");
  await transcript(bridge, PEOPLE, join(dir, "feed-after-wave-2.txt"));

  // The async card says a paused person can be resumed on Participants.
  // Follow that instruction the way a host would: open the row menu.
  await page.getByRole("button", { name: "2 Participants", exact: true }).click();
  await page.getByRole("button", { name: "Actions for theo" }).click();
  await shot(page, dir, 22, "participant-row-menu");
  await read(page, "participant row menu");
  await page.getByRole("menuitem", { name: "Resume offers" }).click();
  await page.waitForTimeout(500);
  await shot(page, dir, 23, "mouse-resume-result");
  await read(page, "after mouse resume");
  // Theo is ready now, so the menu offers the opposite action. Prove the
  // menu is reachable from the keyboard without changing the state again.
  await page.getByRole("button", { name: "Actions for theo" }).click();
  await page.getByRole("menuitem", { name: "Pause offers" }).focus();
  await page.keyboard.press("Escape");
  await page.waitForTimeout(400);
  await shot(page, dir, 24, "keyboard-menu-result");
  await read(page, "after keyboard menu");

  // --- Late seed -------------------------------------------------------
  await act(bridge, "ada", "seed");
  await page.waitForTimeout(300);
  await page.reload();
  await shot(page, dir, 25, "late-seed-arrived");
  await read(page, "late seed");
  const lateRow = page.getByRole("button", { name: /Open: .*late seed/i });
  if (await lateRow.count()) {
    await lateRow.first().click();
  }
  await shot(page, dir, 26, "late-seed-open");
  await read(page, "late seed open");
  // The Next step owns the queue, and a wave cannot start while it waits.
  // The seed cannot be accepted at the cap, so decline it now.
  const decline = page.getByRole("button", { name: "Decline", exact: true });
  if (await decline.isVisible().catch(() => false)) {
    await decline.click();
    await page.waitForTimeout(400);
    await read(page, "late seed declined early");
  }

  // --- Refused file: wrong extension -----------------------------------
  await page.getByRole("button", { name: "Send offers now" }).click();
  await expect(page.locator(".toast")).toContainText("Wave dispatched");
  await page.reload();
  await shot(page, dir, 27, "offers-before-bad-file");
  await act(bridge, "theo", "claim");
  await waitAssignment(bridge, "theo", "Claimed");
  await submitAs(bridge, "theo", "theo-edit.exe");
  await page.waitForTimeout(400);
  await page.reload();
  await shot(page, dir, 28, "host-after-refused-file");
  await read(page, "host after refused file");
  note("theo feed after refused file", (await dms(bridge, "theo")).join("\n\n---\n\n"));

  // --- People screen and settings (backups) ----------------------------
  await page.getByRole("button", { name: "2 Participants", exact: true }).click();
  await shot(page, dir, 29, "participants");
  await read(page, "participants");
  await page.getByRole("button", { name: "Actions for selma" }).click();
  await shot(page, dir, 30, "participant-row-menu-selma");
  await read(page, "participant row menu selma");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.waitForTimeout(800);
  await shot(page, dir, 31, "settings-backups");
  await read(page, "settings backups");
  const backups = page.getByRole("heading", { name: "Backups and restore" });
  if (await backups.count()) {
    await backups.scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    await shot(page, dir, 32, "backups-card");
    await read(page, "backups card");
  }

  // --- Reveal and the ZIP ----------------------------------------------
  await page.getByRole("button", { name: "4 Reveal", exact: true }).click();
  await page.waitForTimeout(500);
  await shot(page, dir, 33, "reveal-studio");
  await read(page, "reveal before publish");
  await page.getByRole("button", { name: "Publish reveal" }).click();
  await shot(page, dir, 34, "reveal-publish-dialog");
  await read(page, "reveal publish dialog");
  // Click publish with a late seed still waiting and a claim still open.
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Publish reveal" })
    .click();
  await page.waitForTimeout(700);
  await shot(page, dir, 35, "publish-refused-toast");
  await read(page, "publish refused");
  const cancelRefusal = page
    .getByRole("dialog")
    .getByRole("button", { name: "Cancel" });
  if (await cancelRefusal.isVisible().catch(() => false)) {
    await cancelRefusal.click();
  }
  // Handle the late seed first.
  await page.getByRole("button", { name: "Mission control", exact: true }).click();
  const lateAgain = page.getByRole("button", { name: /Open: .*late seed/i });
  if (await lateAgain.count()) {
    await lateAgain.first().click();
    await shot(page, dir, 36, "late-seed-before-decline");
    await read(page, "late seed before decline");
    const queue = page.locator("section.next-call");
    await queue.getByRole("button", { name: "Decline", exact: true }).click();
    await page.waitForTimeout(400);
    await shot(page, dir, 37, "late-seed-declined");
    await read(page, "after late seed declined");
  }
  // The refused file left theo's claim open. Give the host the honest next
  // step: theo sends a valid file, then the host publishes.
  await act(bridge, "theo", "submit");
  await waitAssignment(bridge, "theo", "Submitted");
  await page.reload();
  await page.getByRole("button", { name: "4 Reveal", exact: true }).click();
  await page.waitForTimeout(400);
  if (await page.getByRole("button", { name: "Publish reveal" }).isVisible()) {
    await page.getByRole("button", { name: "Publish reveal" }).click();
  }
  await shot(page, dir, 38, "reveal-publish-dialog-ready");
  await read(page, "reveal publish dialog ready");
  const publish = page
    .getByRole("dialog")
    .getByRole("button", { name: "Publish reveal" });
  if (await publish.isVisible()) {
    await publish.click();
  }
  await page.waitForTimeout(700);
  await shot(page, dir, 39, "reveal-after-publish");
  await read(page, "after publish");
  const showNames = page.getByRole("button", { name: "Show names" });
  if (await showNames.count()) {
    await showNames.click();
    await page.waitForTimeout(300);
    await shot(page, dir, 40, "reveal-names-confirm");
    const confirm = page
      .getByRole("dialog")
      .getByRole("button", { name: "Show names" });
    if (await confirm.isVisible()) {
      await confirm.click();
      await page.waitForTimeout(400);
    }
    await shot(page, dir, 41, "reveal-names-shown");
    await read(page, "reveal names shown");
  }
  if (await page.getByRole("button", { name: "Export ZIP" }).isVisible()) {
    await page.getByRole("button", { name: "Export ZIP" }).click();
    await page.waitForTimeout(1000);
    await shot(page, dir, 42, "zip-exported");
    await read(page, "after zip export");
  }

  await transcript(bridge, PEOPLE, join(dir, "participant-feed.txt"));
  writeFileSync(join(dir, "screen-text.txt"), notes.join("\n"), "utf8");
});
