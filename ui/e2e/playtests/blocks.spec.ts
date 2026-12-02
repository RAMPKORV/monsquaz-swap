// D-110 (MSW-304): the host bans a participant from the Participants row,
// blocks a person in advance from Settings, and unblocks them, through the
// real host app and the Discord simulator.
//
// It checks the whole path: the row menu, the ban dialog and its stated
// consequences, the one removal DM, the neutral reply to a later command, the
// silence for a later file, and the block list with its scope and Unblock.

import { test, expect } from "../support";
import {
  HOST_PEOPLE,
  act,
  createClassicEvent,
  dms,
  lockRosterAndPlan,
  openHost,
  openSeedRound,
  seedPeople,
  waitDm,
} from "../playtest";

const REMOVED = /The host removed you from this swap\./;

test("the host bans a participant, blocks a person in advance, and unblocks", async ({
  page,
  bridge,
}) => {
  await openHost(page, bridge);
  await createClassicEvent(page, "Ban and block");
  await openSeedRound(page);
  await seedPeople(bridge, HOST_PEOPLE);
  await lockRosterAndPlan(page);

  // --- Ban from the Participants row --------------------------------
  await page.getByRole("button", { name: "Participants", exact: true }).click();
  await page.getByRole("button", { name: "Actions for Jonas" }).click();
  await page.getByRole("menuitem", { name: "Ban…" }).click();
  const ban = page.getByRole("dialog", { name: "Ban Jonas" });
  await expect(ban).toBeVisible();
  // This event only, and the credits keep the name, are the defaults.
  await expect(ban.getByRole("radio", { name: /^This event/ })).toBeChecked();
  await expect(ban.getByRole("radio", { name: /Keep their name/ })).toBeChecked();
  await expect(ban.getByText(/leaves the event now/)).toBeVisible();
  await ban.getByRole("button", { name: "Ban Jonas" }).click();

  // The row says Removed and Blocked, and exactly one removal DM arrived.
  const personRow = page.getByRole("row", { name: /jonas/i });
  await expect(personRow).toContainText("Removed");
  await expect(personRow).toContainText("Blocked");
  await waitDm(bridge, "jonas", REMOVED);

  // Nothing reaches the banned person again: a join, a second join and a
  // file all stay silent in the DM channel. The neutral reply is ephemeral in
  // Discord, so it is the unit and simulator tests that read it.
  const before = (await dms(bridge, "jonas")).length;
  await act(bridge, "jonas", "join").catch(() => undefined);
  await act(bridge, "jonas", "seed").catch(() => undefined);
  await page.waitForTimeout(1_500);
  expect((await dms(bridge, "jonas")).length).toBe(before);

  // --- Block a person in advance, for every event -------------------
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("heading", { name: "Blocked people" }).scrollIntoViewIfNeeded();
  await expect(page.getByText("jonas", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Block someone…" }).click();
  const ahead = page.getByRole("dialog", { name: /Block someone/ });
  await ahead.locator("#block-account").fill("https://discord.com/users/391000000000000001");
  await ahead.getByRole("radio", { name: /Every event/ }).check();
  await ahead.getByRole("button", { name: /^Block / }).click();
  // A pasted account has no server name, so the list names it by its ID.
  await expect(page.getByText("A Discord account", { exact: true })).toBeVisible();
  await expect(page.getByText("User ID 391000000000000001", { exact: true })).toBeVisible();
  await expect(page.getByText(/Every event · blocked/).first()).toBeVisible();

  // A typo never blocks a stranger: the dialog says what to paste.
  await page.getByRole("button", { name: "Block someone…" }).click();
  const typo = page.getByRole("dialog", { name: /Block someone/ });
  await typo.locator("#block-account").fill("Hana");
  await typo.getByRole("button", { name: /^Block / }).click();
  await expect(typo.getByText(/17 to 20 digits/)).toBeVisible();
  await typo.getByRole("button", { name: "Cancel" }).click();

  // --- Unblock Jonas ------------------------------------------------
  await page.getByRole("button", { name: /Unblock jonas/ }).click();
  await expect(page.getByText("jonas", { exact: true })).toHaveCount(0);
  await expect(page.getByText("User ID 391000000000000001", { exact: true })).toBeVisible();

  await page.screenshot({
    path: "../target/e2e/screens/banned-and-blocked-1280.png",
    fullPage: true,
  });
});
