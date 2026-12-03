// The wave-2 evidence: a participant who blocks the bot's DMs still receives
// the offer and the track file in a private thread, and the host sees it.

import { expect, test } from "../support";
import {
  HOST_PEOPLE,
  blockDms,
  control,
  createClassicEvent,
  lockRosterAndPlan,
  openFirstExchange,
  openHost,
  openSeedRound,
  seedPeople,
  waitAssignment,
  waitAuditAction,
  waitFallbackPost,
} from "../playtest";

test("a blocked DM falls back to a private thread the host can see", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Blocked DMs");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);

  // mira blocks the bot before the offer leaves the outbox.
  await blockDms(bridge, "mira");
  await lockRosterAndPlan(page);
  await openFirstExchange(page);

  const offer = await waitFallbackPost(bridge, "mira", /A track for you/);
  expect(offer.content).toMatch(
    /A track for you\. Claim it, edit it, and send it back by <t:\d+:F> \(<t:\d+:R>\)\./,
  );

  // The offer is still claimable from the thread.
  await control(bridge, "claim", "mira");
  const assignment = await waitAssignment(bridge, "mira", "Claimed");
  expect(assignment.trackCode).not.toBeNull();
  const file = await waitFallbackPost(bridge, "mira", /\.mod$/);
  expect(file.attachments.some((name) => name.endsWith(".mod"))).toBe(true);

  // The host sees the delivery failure and the fallback in the audit log.
  await waitAuditAction(bridge, "delivery.fallback");
  await page.reload();
  await page.getByRole("button", { name: "Audit log", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Audit log" }),
  ).toBeVisible();
  await expect(page.locator("code", { hasText: "delivery.fallback" }).first()).toBeVisible();
  await page.screenshot({
    path: "../target/e2e/screens/playtest-blocked-dms-1280.png",
    fullPage: true,
  });
});
