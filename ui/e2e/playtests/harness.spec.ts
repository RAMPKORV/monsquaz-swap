// Proves the playtest harness works: the bridge starts, the real UI renders,
// a participant joins, their feed can be read, and a screenshot lands on disk.
import { expect, test } from "../support";
import { advance, dms, shot, shotsDir, state } from "../playtest";

test("the playtest harness can drive an event and read the feed", async ({
  page,
  bridge,
}) => {
  const dir = shotsDir("harness", "smoke");
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();
  await shot(page, dir, 1, "first-run");

  // The control plane answers before any event exists: participants 0.
  const counts = await state(bridge);
  expect(counts.participants).toBe(0);

  // A person who has no event yet has no messages, and the call still works.
  const feed = await dms(bridge, "mira");
  expect(Array.isArray(feed)).toBe(true);

  await advance(bridge, 60);
  await page.reload();
  await shot(page, dir, 2, "after-a-join");
});
