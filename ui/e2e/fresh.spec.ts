import { expect, test } from "./support";

// A fresh install has no event. Every event destination is an expected state,
// never a crash: it shows the create path, and no error state appears.
test("a fresh install reaches every event screen without an error", async ({
  page,
  bridge,
}) => {
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();

  const steps = [
    ["2 Participants", "Participants"],
    ["3 Schedule", "Schedule planner"],
    ["4 Reveal", "Reveal show"],
    ["1 Setup", "Event setup"],
  ];
  for (const [step, heading] of steps) {
    await page.getByRole("button", { name: step, exact: true }).click();
    await expect(
      page.getByRole("heading", { level: 1, name: heading }),
    ).toBeVisible();
    await expect(page.getByText("Couldn't start")).toHaveCount(0);
    await expect(page.getByText("MSW-UI-001")).toHaveCount(0);
    if (heading === "Event setup") {
      await expect(page.locator("#event-name")).toBeVisible();
      continue;
    }
    await expect(
      page.getByText("Create an event first. This screen opens after you create one."),
    ).toBeVisible();
    await page.getByRole("button", { name: "Open event setup" }).click();
    await expect(page.locator("#event-name")).toBeVisible();
  }

  // The palette offers the same destinations; each one also ends at the
  // create path, and none shows the error state.
  const commands = [
    ["Go to participants", "Participants"],
    ["Go to schedule planner", "Schedule planner"],
    ["Go to reveal show", "Reveal show"],
    ["Go to audit log", "Audit log"],
  ];
  for (const [command, heading] of commands) {
    await page.getByRole("button", { name: /Jump to/ }).click();
    await page.getByRole("option", { name: new RegExp(command) }).click();
    await expect(
      page.getByRole("heading", { level: 1, name: heading }),
    ).toBeVisible();
    await expect(page.getByText("Couldn't start")).toHaveCount(0);
    await expect(page.getByText("MSW-UI-001")).toHaveCount(0);
    await page.getByRole("button", { name: "Open event setup" }).click();
    await expect(page.locator("#event-name")).toBeVisible();
  }
});
