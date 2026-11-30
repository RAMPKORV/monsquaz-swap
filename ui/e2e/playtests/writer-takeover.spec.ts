// The wave-2 evidence: a second computer can hold the writer lock, and the
// host can take it back. The Settings backup card that shows this state cannot
// render in the bridge yet (MSW-197), so the takeover is a control and the
// host-visible proof is the audit entry.

import { expect, test } from "../support";
import {
  HOST_PEOPLE,
  createClassicEvent,
  holdWriterLock,
  openHost,
  openSeedRound,
  seedPeople,
  takeOverWriter,
  waitAuditAction,
  writerStatus,
} from "../playtest";

test("the host takes the bot lock back from a second computer", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Second computer");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);

  expect((await writerStatus(bridge)).state).toBe("free");

  const held = await holdWriterLock(bridge);
  expect(held.state).toBe("foreign");
  expect(held.machine).toBe("second-c");

  const taken = await takeOverWriter(bridge);
  expect(taken.state).toBe("own");
  expect(taken.epoch).toBeGreaterThan(held.epoch);

  // The host sees the takeover in the audit log, with the next step implied.
  await waitAuditAction(bridge, "Writer takeover");
  await page.reload();
  await page.getByRole("button", { name: "Audit log", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Audit log" }),
  ).toBeVisible();
  const row = page
    .locator("tr", { hasText: "Writer takeover" })
    .first();
  await expect(row).toBeVisible();
  await expect(row).toContainText("Host");
  await page.screenshot({
    path: "../target/e2e/screens/playtest-writer-takeover-1280.png",
    fullPage: true,
  });
});
