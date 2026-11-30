// The wave-2 evidence: the host can force the bot offline during a round and
// bring it back, and the round keeps running.

import { expect, test } from "../support";
import {
  HOST_PEOPLE,
  createClassicEvent,
  lockRosterAndPlan,
  openFirstExchange,
  openHost,
  openSeedRound,
  seedPeople,
  setGateway,
} from "../playtest";

test("the host takes the bot offline and online during a round", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Bot offline");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);
  await lockRosterAndPlan(page);
  await openFirstExchange(page);
  await setGateway(bridge, true);
  await page.reload();
  await expect(page.getByRole("button", { name: /Bot ok/ })).toBeVisible({
    timeout: 30_000,
  });

  await setGateway(bridge, false);
  await page.reload();
  await expect(
    page.getByRole("button", { name: /Bot (reconnecting|offline)/ }),
  ).toBeVisible({ timeout: 30_000 });

  // The round does not auto-advance while the bot is away.
  await expect(
    page.getByRole("listitem").filter({ hasText: "R02" }).first(),
  ).toBeVisible();

  await setGateway(bridge, true);
  await page.reload();
  await expect(page.getByRole("button", { name: /Bot ok/ })).toBeVisible({
    timeout: 30_000,
  });
  await page.screenshot({
    path: "../target/e2e/screens/playtest-gateway-online-1280.png",
    fullPage: true,
  });
});
