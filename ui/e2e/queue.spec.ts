import {
  expect,
  test,
  bridgeToken,
  control,
  runNextStep,
  waitEvent,
  waitAssignment,
} from "./support";

const PEOPLE = ["mira", "jonas", "selma", "theo"];

test("the host stops a running queue and publishes", async ({ page, bridge }) => {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);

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

  await page.getByRole("button", { name: "Setup", exact: true }).click();
  await page.locator("#event-name").fill("Stopped Queue");
  await page.locator("label.choice-card", { hasText: "A shared queue" }).click();
  await page.getByRole("button", { name: "Review settings" }).click();
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(page.getByRole("heading", { name: "Stopped Queue", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Open joining" }).click();
  for (const user of PEOPLE) {
    await control(bridge, "join", user);
    await control(bridge, "seed", user);
  }
  await waitRoster(bridge, 4, 4);
  await page.reload();
  await page
    .getByRole("region", { name: "Close joining" })
    .getByRole("button", { name: "Close joining", exact: true })
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close joining", exact: true })
    .click();
  await runNextStep(page, "Start queue");
  await waitEvent(bridge, "Active");
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();

  // D-125: Stop the queue is on mission control and takes one confirmation.
  await page.getByRole("button", { name: "Stop the queue" }).click();
  const dialog = page.getByRole("dialog", { name: "Stop the queue?" });
  await expect(dialog).toContainText("Open offers and claimed turns finish.");
  await expect(dialog).toContainText(/tracks? (?:is|are) still out now/);
  await dialog.getByRole("button", { name: "Stop the queue", exact: true }).click();
  await expect(page.locator(".toast")).toContainText("Queue stopped");
  await expect(page.getByRole("button", { name: "Stop the queue" })).toHaveCount(0);

  // Open offers and claimed turns finish after the stop. The people still
  // claim and submit their turns, and Publish then opens.
  for (const user of PEOPLE) {
    await control(bridge, "claim", user);
    await waitAssignment(bridge, user, "Claimed");
    await control(bridge, "submit", user);
    await waitAssignment(bridge, user, "Submitted");
  }
  await page.reload();
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();

  // The stop opens Publish. The reveal names the tracks that never finished.
  await page.getByRole("button", { name: "Reveal", exact: true }).click();
  await page.getByRole("button", { name: "Publish reveal" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Publish reveal" }).click();
  await expect(page.getByText("Published", { exact: true })).toBeVisible();
});

test("the host runs a queue from intake to the reveal", async ({ page, bridge }) => {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);

  // Connect the bot.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Add bot key" }).click();
  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Check key" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await page.locator("#bot-guild").selectOption({ label: "Monsquaz Swap Test Guild" });
  await expect(page.locator("#bot-announcement option")).toHaveCount(3);
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await page.getByRole("button", { name: "Save connection" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  await page.getByRole("button", { name: "Done" }).click();

  // Create the queue event.
  await page.getByRole("button", { name: "Setup", exact: true }).click();
  await page.locator("#event-name").fill("Browser Queue");
  // The mode choice is a card around a visually hidden radio.
  await page.locator("label.choice-card", { hasText: "A shared queue" }).click();
  await expect(page.getByRole("radio", { name: /Queue/ })).toBeChecked();
  // The queue numbers sit in Advanced.
  await page.getByText("Advanced", { exact: true }).click();
  await page.locator("#queue-claims").fill("2");
  await page.getByRole("button", { name: "Review settings" }).click();
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(page.getByRole("heading", { name: "Browser Queue", exact: true })).toBeVisible();

  // Open seed intake and collect four seeds.
  await page.getByRole("button", { name: /Upload (a |the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await page.getByRole("button", { name: "Open joining" }).click();
  for (const user of PEOPLE) {
    await control(bridge, "join", user);
    await control(bridge, "seed", user);
  }
  await waitRoster(bridge, 4, 4);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Browser Queue", exact: true })).toBeVisible();

  // Close joining and start the queue.
  // The Next step carries the close action; it opens the seed card's dialog.
  await page
    .getByRole("region", { name: "Close joining" })
    .getByRole("button", { name: "Close joining", exact: true })
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close joining", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText("Joining closed");
  await runNextStep(page, "Start queue");
  await expect(page.locator(".toast")).toContainText("The first batch went out");
  await waitEvent(bridge, "Active");
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();

  // MSW-279: the start sends the first batch, so every ready person holds an
  // offer. No call asks for a batch that would send nothing, and the page
  // says when the next batch goes out by itself.
  await expect(page.getByRole("button", { name: "Send offers now" })).toHaveCount(0);
  await expect(page.getByText(/Nothing needs you\. Batch \d+ goes out by itself/)).toBeVisible();

  // The queue language at every review width and theme (MSW-204).
  const widths: Array<[number, number]> = [
    [1280, 800],
    [1024, 700],
    [640, 400],
  ];
  for (const theme of ["dark", "light"] as const) {
    for (const [width, height] of widths) {
      await page.setViewportSize({ width, height });
      await page.goto(`${bridge.url}?theme=${theme}&view=mission`);
      await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();
      await page.screenshot({
        path: `../target/e2e/screens/queue-mission-${theme}-${width}.png`,
        fullPage: true,
      });

      await page.goto(`${bridge.url}?theme=${theme}&view=settings`);
      const releaseCard = page.getByRole("region", { name: "Notifications" });
      await expect(releaseCard).toBeVisible();
      await releaseCard.screenshot({
        path: `../target/e2e/screens/queue-release-card-${theme}-${width}.png`,
      });

      await page.goto(`${bridge.url}?theme=${theme}&view=plan`);
      await expect(page.getByRole("button", { name: "Queue", exact: true })).toBeVisible();
      await expect(page.getByRole("heading", { level: 1, name: "Queue" })).toBeVisible();
      await expect(page.getByRole("button", { name: "Send now" })).toBeVisible();
      await page.screenshot({
        path: `../target/e2e/screens/queue-page-${theme}-${width}.png`,
        fullPage: true,
      });
    }
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(bridge.url);
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();

  // Every person claims the offer of the first batch and submits.
  for (const user of PEOPLE) {
    await control(bridge, "claim", user);
    await waitAssignment(bridge, user, "Claimed");
    await control(bridge, "submit", user);
    await waitAssignment(bridge, user, "Submitted");
  }

  // The queue overview shows real coverage.
  await page.reload();
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();
  await expect(
    page.getByText(/4 claimed · 0 offered, not claimed yet · 4 still to offer · 8 in all/),
  ).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/queue-1280.png",
    fullPage: true,
  });

  // D-124: the queue must be done before the reveal. Send the second batch
  // and finish every turn, so the publish gate opens truthfully.
  await runNextStep(page, "Send now");
  for (const user of PEOPLE) {
    await waitAssignment(bridge, user, "Offered");
    await control(bridge, "claim", user);
    await waitAssignment(bridge, user, "Claimed");
    await control(bridge, "submit", user);
    await waitAssignment(bridge, user, "Submitted");
  }
  await page.reload();
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();
  await expect(
    page.getByText(/8 claimed · 0 offered, not claimed yet · 0 still to offer · 8 in all/),
  ).toBeVisible();

  // Publish the reveal.
  await page.getByRole("button", { name: "Reveal", exact: true }).click();
  await page.getByRole("button", { name: "Publish reveal" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Publish reveal" }).click();
  await expect(page.getByText("Published", { exact: true })).toBeVisible();
  await expect(page.getByText(/Browser Queue/).first()).toBeVisible();

  // The minimum width still fits the reveal screen.
  await page.setViewportSize({ width: 1024, height: 700 });
  await page.reload();
  await expect(page.getByRole("heading", { name: "Queue", exact: true })).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/queue-1024.png",
    fullPage: true,
  });
  await page.getByRole("button", { name: "Reveal", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth,
  );
  expect(overflow).toBeLessThanOrEqual(1);
  await page.screenshot({
    path: "../target/e2e/screens/queue-reveal-1024.png",
    fullPage: true,
  });

  // The reveal and its export note in wave language, at every width.
  for (const theme of ["dark", "light"] as const) {
    for (const [width, height] of [
      [1280, 800],
      [1024, 700],
      [640, 400],
    ] as Array<[number, number]>) {
      await page.setViewportSize({ width, height });
      await page.goto(`${bridge.url}?theme=${theme}&view=reveal`);
      await expect(page.getByRole("heading", { name: "Reveal show" })).toBeVisible();
      await page.screenshot({
        path: `../target/e2e/screens/queue-reveal-${theme}-${width}.png`,
        fullPage: true,
      });
      const exportNote = page.locator(".reveal-header");
      await expect(exportNote.getByRole("button", { name: "Export ZIP" })).toBeVisible();
      await exportNote.screenshot({
        path: `../target/e2e/screens/queue-export-note-${theme}-${width}.png`,
      });
    }
  }
});

async function waitRoster(bridge: { url: string }, people: number, tracks: number): Promise<void> {
  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline) {
    const response = await fetch(`${bridge.url}/api/control/state`);
    const body = (await response.json()) as {
      value: { participants: number; tracks: number };
    };
    if (body.value.participants === people && body.value.tracks === tracks) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error("the queue roster did not become ready");
}
