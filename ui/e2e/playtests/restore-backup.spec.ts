// The wave-2 evidence: the host restores an older backup in the middle of an
// event. The event rolls back, the round action returns, and the audit log
// shows the restore. The bot stays off until the host reconnects it.

import { expect, test } from "../support";
import {
  HOST_PEOPLE,
  advanceClock,
  control,
  createBackup,
  createClassicEvent,
  lockRosterAndPlan,
  openFirstExchange,
  openHost,
  openSeedRound,
  restoreBackup,
  seedPeople,
  setGateway,
  waitAssignment,
  waitAuditAction,
} from "../playtest";

test("an older backup is restored mid-event and the host sees the rollback", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Mid-event restore");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);
  await lockRosterAndPlan(page);

  // The backup is from before the first exchange.
  const backup = await createBackup(bridge);

  await openFirstExchange(page);
  await advanceClock(bridge, 60 * 60);
  await control(bridge, "claim", "mira");
  await waitAssignment(bridge, "mira", "Claimed");
  await control(bridge, "submit", "mira");
  await waitAssignment(bridge, "mira", "Submitted");

  await restoreBackup(bridge, backup);

  // The bot is off after a restore, as in the product. The host sees the next
  // step: open the connection settings and reconnect the bot.
  await page.reload();
  await expect(
    page.getByRole("button", { name: /Bot (offline|reconnecting)/ }),
  ).toBeVisible({ timeout: 30_000 });
  await expect(
    page.getByRole("heading", { name: "The bot is offline" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Open connection settings" }),
  ).toBeVisible();

  // The host sees the earlier state: no round is open, and R01 still has the
  // four seeds.
  await expect(
    page.getByRole("listitem").filter({ hasText: "Current round" }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("listitem").filter({ hasText: "R01" }).first(),
  ).toContainText("4 seeds");

  await waitAuditAction(bridge, "Backup restored");
  await page.reload();
  await page.getByRole("button", { name: "Audit log", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Audit log" }),
  ).toBeVisible();
  await expect(
    page.locator("code", { hasText: "Backup restored" }).first(),
  ).toBeVisible();

  // The next step is Reconnect bot, then the round action returns.
  await setGateway(bridge, true);
  await page.reload();
  await expect(page.getByRole("button", { name: /Bot ok/ })).toBeVisible({
    timeout: 30_000,
  });
  await expect(
    page.getByRole("button", { name: "Open Round 2" }),
  ).toBeVisible({ timeout: 30_000 });
  await page.screenshot({
    path: "../target/e2e/screens/playtest-restore-1280.png",
    fullPage: true,
  });
});
