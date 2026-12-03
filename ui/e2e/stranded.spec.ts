import {
  bridgeToken,
  bridgeValue,
  control,
  expect,
  test,
  waitAssignment,
  type Bridge,
  runNextStep,
} from "./support";

const PEOPLE = ["mira", "jonas", "selma"];

/** Move the fake clock past the round deadline, so an unclaimed offer expires. */
async function advancePastDeadline(bridge: Bridge): Promise<void> {
  await bridgeValue(bridge, "/api/control/clock", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ seconds: 49 * 60 * 60 }),
  });
}

/**
 * MSW-253: one skip and one missed deadline leave stranded tracks. The host
 * must see "Open Round 3" with the empty tracks named and the pass inline, and
 * must reach the reveal without a second detour.
 */
test("a round with stranded tracks opens the next round and reveals", async ({ page, bridge }) => {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);

  // Connect the bot through the real setup dialog and the simulator.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Add bot key" }).click();
  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Check key" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await page.locator("#bot-guild").selectOption({ label: "Monsquaz Swap Test Guild" });
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await page.getByRole("button", { name: "Save connection" }).click();
  await page.getByRole("button", { name: "Done" }).click();

  // A short classic event: three rounds at most (Round 1 and two more).
  await page.getByRole("button", { name: "Setup", exact: true }).click();
  await page.locator("#event-name").fill("Stranded Round");
  await page.getByText("Advanced", { exact: true }).click();
  await page.locator("#rounds").fill("3");
  await page.getByRole("button", { name: "Review settings" }).click();
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(page.getByRole("heading", { name: "Stranded Round", exact: true })).toBeVisible();

  await page.getByRole("button", { name: /Upload (a |the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await page.getByRole("button", { name: "Open Round 1" }).click();
  for (const user of PEOPLE) {
    await control(bridge, "join", user);
    await control(bridge, "seed", user);
  }
  await page.reload();
  // Every seed is in, so the next step locks the roster. The join phase owns
  // the close-and-lock dialog.
  await page.getByRole("button", { name: "Close Round 1", exact: true }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close Round 1", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText("Round 1 closed");
  await runNextStep(page, "Open schedule planner");
  await page.getByRole("button", { name: "Generate plan" }).click();
  await page.getByRole("button", { name: "Lock schedule", exact: true }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Lock schedule" }).click();
  await page.getByRole("button", { name: /^Mission control/ }).click();
  await expect(page.getByRole("button", { name: "Open Round 2" })).toBeVisible();
  await page.getByRole("button", { name: "Open Round 2" }).click();
  await expect(page.locator(".toast")).toContainText("Round 2 opened");

  // Two people skip after the claim. One never answers, so the offer expires
  // at the deadline: one skip plus one missed deadline.
  for (const user of ["mira", "jonas"]) {
    await control(bridge, "claim", user);
    await waitAssignment(bridge, user, "Claimed");
    await control(bridge, "skip", user);
    await waitAssignment(bridge, user, "SkippedAfterClaim");
  }
  await advancePastDeadline(bridge);
  // The engine expires the open offer on its next tick. Wait for it, so the
  // round is complete before the reload (the screenshot and next step read
  // one settled state).
  await waitAssignment(bridge, "selma", "Expired");

  // The round is complete apart from the empty tracks. The next step is the
  // next round, not a stranded track card.
  await page.reload();
  await expect(page.getByText("Round 2 complete · Round 3 is ready")).toBeVisible();
  expect(await page.getByText(/needs someone/).count()).toBe(0);
  await expect(page.getByText(/will stay empty\./)).toBeVisible();
  const primary = page.getByRole("button", { name: "Open Round 3" });
  await expect(primary).toBeVisible();
  const pass = page.getByRole("button", { name: /^Pass .+ track unchanged$/ });
  await expect(pass).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/stranded-next-step-1280.png",
    fullPage: true,
  });

  // The pass sits on the same card, and the round card still shows the gaps.
  await pass.click();
  await page
    .getByRole("dialog", { name: /^Pass .+ track unchanged\?$/ })
    .getByRole("button", { name: "Pass the track unchanged" })
    .click();
  await expect(page.locator(".toast")).toContainText("Track passed unchanged");
  await page.reload();
  await expect(page.getByText(/will stay empty\./)).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/stranded-round-card-1280.png",
    fullPage: true,
  });

  // The next round opens directly, and every turn is resolved.
  await page.getByRole("button", { name: "Open Round 3" }).click();
  await expect(page.locator(".toast")).toContainText("Round 3 opened");
  for (const user of PEOPLE) {
    await control(bridge, "claim", user);
    await waitAssignment(bridge, user, "Claimed");
    await control(bridge, "submit", user);
    await waitAssignment(bridge, user, "Submitted");
  }

  // Reveal the event.
  await page.reload();
  await page.getByRole("button", { name: "Reveal event" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Publish reveal" }).click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/stranded-reveal-1280.png",
    fullPage: true,
  });
});
