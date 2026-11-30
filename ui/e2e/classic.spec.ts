import { readFileSync, statSync } from "node:fs";
import {
  blockDms,
  bridgeToken,
  control,
  expect,
  test,
  waitAssignment,
  waitEvent,
  waitFallbackPost,
  type Bridge,
} from "./support";

const ACTIVE = ["mira", "jonas", "selma", "theo", "ines"];
const PEOPLE: Record<string, string> = {
  mira: "910000000000000001",
  jonas: "910000000000000002",
  selma: "910000000000000003",
  theo: "910000000000000004",
  ines: "910000000000000005",
  ada: "910000000000000006",
  rune: "910000000000000007",
};

test("the host runs a classic event from setup to the reveal ZIP", async ({
  page,
  bridge,
}) => {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);

  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();

  // Connect the bot through the real setup dialog and the simulator.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Add bot key" }).click();
  await expect(
    page.getByRole("heading", { name: "Connect the Discord bot" }),
  ).toBeVisible();
  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Check key" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await expect(page.locator("#bot-guild option")).toHaveCount(1);
  await expect(page.locator("#bot-guild option")).toContainText(
    "Monsquaz Swap Test Guild",
  );
  await page
    .locator("#bot-guild")
    .selectOption({ label: "Monsquaz Swap Test Guild" });
  await expect(page.locator("#bot-announcement option")).toContainText([
    "announcements",
    "reveal",
    "general",
  ]);
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await page.getByRole("button", { name: "Save connection" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  // The owner is the default recipient, so the host types no user id.
  await page
    .getByRole("button", { name: "Send a test message (optional)" })
    .click();
  await expect(page.getByText("Test message sent to Mira.")).toBeVisible();
  await page.getByRole("button", { name: "Done" }).click();

  // Create the event in the setup wizard.
  await page.getByRole("button", { name: "1 Setup", exact: true }).click();
  await page.locator("#event-name").fill("Browser Classic");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(
    page.getByRole("heading", { name: "Browser Classic", exact: true }),
  ).toBeVisible();

  // Upload the pack and open the seed round.
  await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await page.getByRole("button", { name: "Open Round 1" }).click();
  await expect(page.getByText(/Round 1 · Seed round/)).toBeVisible();

  // Five people send a seed. One person joins without a seed.
  for (const user of ACTIVE) {
    await control(bridge, "join", user);
    await control(bridge, "seed", user);
  }
  await control(bridge, "join", "rune");
  await waitParticipant(bridge, 6, 5);
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Browser Classic", exact: true }),
  ).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/classic-seed-round-1280.png",
    fullPage: true,
  });

  // Lock the roster.
  await page.getByRole("button", { name: "Close joining", exact: true }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close and lock roster", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText("Seed round closed");

  // Generate the schedule and lock it.
  await page.getByRole("button", { name: "Open schedule planner" }).click();
  await expect(
    page.getByRole("heading", { name: "Schedule planner" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Generate plan" }).click();
  await expect(
    page.getByRole("heading", { name: "Assignment matrix" }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Lock schedule", exact: true })
    .first()
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Lock schedule" })
    .click();
  await page.getByRole("button", { name: /^Mission control/ }).click();
  await expect(
    page.getByRole("button", { name: "Open Round 2" }),
  ).toBeVisible();

  // Round 2: five people work, one skips, and one fill-in rescues the track.
  // Mira blocks the bot's DMs, so the offer must use the private-thread
  // fallback (the rig control that used to be GET-only).
  await blockDms(bridge, "mira");
  await page.getByRole("button", { name: "Open Round 2" }).click();
  await expect(page.locator(".toast")).toContainText("Round 2 opened");
  const fallbackOffer = await waitFallbackPost(
    bridge,
    "mira",
    /^A track for you\. Due/,
  );
  expect(fallbackOffer.content).toMatch(/^A track for you\. Due <t:\d+:f>\.$/);
  await blockDms(bridge, "mira", false);

  // Extend the open deadline through the dialog.
  await page.getByRole("button", { name: "Extend deadline" }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Extend deadline" })
    .click();
  await expect(page.locator(".toast")).toContainText("deadline moved");
  let skippedTrack = "";
  for (const user of ACTIVE) {
    await control(bridge, "claim", user);
    const claimed = await waitAssignment(bridge, user, "Claimed");
    if (user === "theo") {
      await control(bridge, "skip", user);
      await waitAssignment(bridge, user, "SkippedAfterClaim");
      skippedTrack = claimed.trackCode ?? "";
      expect(skippedTrack).not.toBe("");
    } else {
      await control(bridge, "submit", user);
      await waitAssignment(bridge, user, "Submitted");
    }
  }

  // The stranded cell in the planner carries the track and round into the
  // fill-in launcher. The host never types the track code or the round.
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Browser Classic", exact: true }),
  ).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/classic-round-progress-1280.png",
    fullPage: true,
  });
  await page.getByRole("button", { name: "3 Schedule", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Schedule planner" }),
  ).toBeVisible();
  await page
    .getByRole("button", {
      name: new RegExp(`^Assign a fill-in for R02 track ${skippedTrack}`),
    })
    .click();
  const fillInDialog = page.getByRole("dialog", { name: "Assign a fill-in" });
  await expect(
    fillInDialog.getByText(skippedTrack, { exact: true }),
  ).toBeVisible();
  const offer = fillInDialog.getByRole("button", { name: /^Offer to / });
  await expect(offer).toBeEnabled();
  const offeredName =
    (await offer.textContent())?.replace(/^Offer to\s+/, "").trim() ?? "";
  const fillIn = Object.entries(PEOPLE).find(
    ([name, id]) =>
      name === offeredName.toLowerCase() || id === offeredName,
  )?.[0];
  if (!fillIn) {
    throw new Error(
      `the offered person ${offeredName} is not a known participant`,
    );
  }
  await offer.click();
  await expect(
    page.getByText("Someone will take the empty track. The offer is queued."),
  ).toBeVisible();
  await control(bridge, "claim", fillIn);
  await waitAssignment(bridge, fillIn, "Claimed");
  await control(bridge, "submit", fillIn);
  await waitAssignment(bridge, fillIn, "Submitted");

  // The handover sheet is a real export from the Schedule screen. The CSV has
  // the exact column header and marks the fill-in cell.
  await page.getByRole("button", { name: "Handover sheet" }).click();
  const handover = page.getByRole("dialog", { name: "Handover sheet" });
  await expect(handover.getByText("Schedule version")).toBeVisible();
  await handover.getByRole("button", { name: "Save CSV" }).click();
  await expect(page.locator(".toast")).toContainText("Handover CSV saved");
  const csv = readFileSync(bridge.handoverCsvPath, "utf8");
  const columns =
    "round,track_code,title,holder,planned_holder,status,fill_in,deadline_utc,file_sha256,version_count";
  expect(csv.split("\r\n")).toContain(columns);
  expect(csv).toContain(skippedTrack);
  expect(csv).toMatch(/,[0-9a-f]{64},/);
  expect(
    csv
      .split("\r\n")
      .some((line) => line.includes(skippedTrack) && line.includes(",yes,")),
  ).toBe(true);

  // The printable page has no script and fits the 1024 px print width.
  await page.getByRole("button", { name: "Handover sheet" }).click();
  await page
    .getByRole("dialog", { name: "Handover sheet" })
    .getByRole("button", { name: "Save printable page" })
    .click();
  await expect(page.locator(".toast")).toContainText(
    "Printable handover page saved",
  );
  const printed = readFileSync(bridge.handoverHtmlPath, "utf8");
  expect(printed).not.toContain("<script");
  expect(printed).toContain("@media print");
  const printPage = await page.context().newPage();
  await printPage.setViewportSize({ width: 1024, height: 900 });
  await printPage.goto(`file://${bridge.handoverHtmlPath}`);
  const printOverflow = await printPage.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth,
  );
  expect(printOverflow).toBeLessThanOrEqual(1);
  await printPage.screenshot({
    path: "../target/e2e/screens/handover-print-1024.png",
    fullPage: true,
  });
  await printPage.close();

  // Rounds 3, 4, and 5: everyone works.
  for (const round of [3, 4, 5]) {
    await page.reload();
    await page.getByRole("button", { name: `Open Round ${round}` }).click();
    await expect(page.locator(".toast")).toContainText(
      new RegExp(`Round ${round} opened`),
    );
    for (const user of ACTIVE) {
      await control(bridge, "claim", user);
      await waitAssignment(bridge, user, "Claimed");
      await control(bridge, "submit", user);
      await waitAssignment(bridge, user, "Submitted");
    }
  }

  // Reveal, then export the ZIP. The mission route uses the same publish
  // dialog and the same confirm as the Reveal tab (MSW-254).
  await page.reload();
  await page.getByRole("button", { name: "Reveal event" }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Publish reveal" })
    .click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  await expect(page.getByText(/Browser Classic/).first()).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/classic-reveal-1280.png",
    fullPage: true,
  });
  await page.getByRole("button", { name: "Export ZIP" }).click();
  await expect(page.locator(".toast")).toContainText("Reveal ZIP saved");
  const zip = readFileSync(bridge.exportPath);
  expect(zip.subarray(0, 2).toString()).toBe("PK");
  expect(statSync(bridge.exportPath).size).toBeGreaterThan(100);

  // The minimum width still fits the reveal screen.
  await page.setViewportSize({ width: 1024, height: 700 });
  await page.reload();
  await page.getByRole("button", { name: "4 Reveal", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth,
  );
  expect(overflow).toBeLessThanOrEqual(1);
  await page.screenshot({
    path: "../target/e2e/screens/classic-reveal-1024.png",
    fullPage: true,
  });
});

async function waitParticipant(
  bridge: Bridge,
  people: number,
  tracks: number,
): Promise<void> {
  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline) {
    const state = (await fetch(`${bridge.url}/api/control/state`).then((r) =>
      r.json(),
    )) as { value: { participants: number; tracks: number } };
    if (
      state.value.participants === people &&
      state.value.tracks === tracks
    ) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error("the seed roster did not become ready");
}
