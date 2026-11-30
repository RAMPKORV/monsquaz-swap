/**
 * The playtest rig for the ugly paths.
 *
 * These helpers drive the bridge controls that the wave-1 run did not have.
 * Each path has one spec under `ui/e2e/playtests/`.
 *
 * Recipes
 * -------
 * Blocked DMs (private-thread fallback)
 *   1. `openHost`, `createClassicEvent`, `openSeedRound`, `seedPeople`.
 *   2. `blockDms(bridge, "mira")` before the roster locks.
 *   3. `lockRosterAndPlan`, `openFirstExchange`.
 *   4. `waitFallbackPost(bridge, "mira", /is available/)` reads what the bot
 *      posted in the private thread; `control(bridge, "claim", "mira")` then
 *      delivers the track file there too.
 *   5. The host reads the audit action `delivery.fallback`.
 *
 * Upload over the cap
 *   1. Reach an open exchange, `control(bridge, "claim", user)`.
 *   2. `uploadRefusedFile(bridge, user, "oversize")` sends 20 MiB + 1 byte.
 *      The event cap is 20 MiB, so the size check runs before the download.
 *   3. The participant reads "That file is larger than this event allows.
 *      Send a smaller file." and the assignment stays Claimed.
 *
 * Wrong content for the extension
 *   1. Same setup, then `uploadRefusedFile(bridge, user, "wrong_content")`.
 *   2. The participant reads "The file was rejected. Check the file and try
 *      again." and the assignment stays Claimed.
 *
 * Gateway offline and online
 *   1. Reach an open exchange, `setGateway(bridge, false)`. Every gateway
 *      socket closes and new connects are refused.
 *   2. The host status chip reads "Bot reconnecting"; the round stays open.
 *   3. `setGateway(bridge, true)` restarts the bot (the Reconnect bot action)
 *      and the chip reads "Bot ok".
 *
 * A second computer holds the writer lock
 *   1. `writerStatus` is `free`.
 *   2. `holdWriterLock(bridge)` claims the lock from `second-computer`, so
 *      `writerStatus` is `foreign` and names `second-c`.
 *   3. `takeOverWriter(bridge)` is the host takeover; the status is `own` and
 *      the audit log shows `Writer takeover`.
 *   Note: the Settings backup card cannot render in the bridge yet, so the
 *   takeover button is not reachable in the browser (MSW-197).
 *
 * Restore an older backup mid-event
 *   1. Reach a locked schedule, `createBackup(bridge)`.
 *   2. Open the exchange, move the clock, let a participant work.
 *   3. `restoreBackup(bridge, id)`; the host sees the earlier state again,
 *      "Open Round 2" returns, and the audit log shows `Backup restored`.
 *   4. `setGateway(bridge, true)` is the Reconnect bot step after a restore.
 */
import { expect, type Page } from "@playwright/test";
import {
  bridgeValue,
  bridgeToken,
  control,
  waitAssignment,
  type Bridge,
} from "./support";

export { control, waitAssignment, waitEvent } from "./support";

export const HOST_PEOPLE = ["mira", "jonas", "selma", "theo"] as const;

/** Settings -> a connected bot that uses the simulator. */
export async function openHost(page: Page, bridge: Bridge): Promise<void> {
  const token = await bridgeToken(bridge);
  await page.goto(bridge.url);
  await expect(
    page.getByRole("heading", { name: "Set up Monsquaz Swap" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Add bot token" }).click();
  await expect(
    page.getByRole("heading", { name: "Connect the Discord bot" }),
  ).toBeVisible();
  await page.locator("#bot-token").fill(token);
  await page.getByRole("button", { name: "Validate token" }).click();
  await expect(page.getByText("Monsquaz Test Bot")).toBeVisible();
  await page
    .locator("#bot-guild")
    .selectOption({ label: "Monsquaz Swap Test Guild" });
  await page.locator("#bot-announcement").selectOption("900000000000000011");
  await page.locator("#bot-reveal").selectOption("900000000000000012");
  await page.getByRole("button", { name: "Save connection" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  await page.getByRole("button", { name: "Done" }).click();
}

/** Create a classic event in the setup wizard. */
export async function createClassicEvent(
  page: Page,
  name: string,
): Promise<void> {
  await page.getByRole("button", { name: "1 Setup", exact: true }).click();
  await page.locator("#event-name").fill(name);
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Create event" }).click();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
}

/** Upload the starter pack and open the seed round. */
export async function openSeedRound(page: Page): Promise<void> {
  await page.getByRole("button", { name: /Upload (the )?starter pack/ }).click();
  await expect(page.getByText(/pack\.zip/)).toBeVisible();
  await page.getByRole("button", { name: "Open Round 1" }).click();
  await expect(page.getByText(/Round 1 · Seed round/)).toBeVisible();
}

/** Join and seed each named participant through the simulator. */
export async function seedPeople(
  bridge: Bridge,
  people: readonly string[] = HOST_PEOPLE,
): Promise<void> {
  for (const person of people) {
    await control(bridge, "join", person);
    await control(bridge, "seed", person);
  }
  await waitParticipantCount(bridge, people.length);
}

/** Lock the roster, generate and lock the schedule, return to mission control. */
export async function lockRosterAndPlan(page: Page): Promise<void> {
  await page.reload();
  await page
    .getByRole("button", { name: "Close seed round and lock roster", exact: true })
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close and lock roster", exact: true })
    .click();
  await expect(page.locator(".toast")).toContainText("Seed round closed");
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
  await page.getByRole("button", { name: "Mission control" }).click();
  await expect(
    page.getByRole("button", { name: "Open Round 2" }),
  ).toBeVisible();
}

/** Open the first exchange round (Round 2 in the host copy). */
export async function openFirstExchange(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Open Round 2" }).click();
  await expect(page.locator(".toast")).toContainText("Round 2 opened");
}

/** Block or allow the bot's direct messages to one participant. */
export async function blockDms(
  bridge: Bridge,
  user: string,
  blocked = true,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/dm", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user, blocked }),
  });
}

export type FallbackMessage = { content: string; attachments: string[] };
export type FallbackThread = {
  id: string;
  name: string;
  messages: FallbackMessage[];
};

/** The private threads a participant can read, with the bot's posts. */
export async function fallbackThreads(
  bridge: Bridge,
  user: string,
): Promise<FallbackThread[]> {
  return (await bridgeValue(
    bridge,
    `/api/control/fallback?user=${encodeURIComponent(user)}`,
  )) as FallbackThread[];
}

/** Wait for a post in the participant's private fallback threads. */
export async function waitFallbackPost(
  bridge: Bridge,
  user: string,
  match: RegExp,
  timeoutMs = 20_000,
): Promise<FallbackMessage> {
  const deadline = Date.now() + timeoutMs;
  let last: FallbackMessage[] = [];
  while (Date.now() < deadline) {
    const messages = (await fallbackThreads(bridge, user)).flatMap(
      (thread) => thread.messages,
    );
    last = messages;
    const found = messages.find(
      (message) =>
        match.test(message.content) ||
        message.attachments.some((name) => match.test(name)),
    );
    if (found) {
      return found;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(
    `no fallback post for ${user} matched ${match}; got ${JSON.stringify(last)}`,
  );
}

/** Send a file that the event must refuse: `oversize` or `wrong_content`. */
export async function uploadRefusedFile(
  bridge: Bridge,
  user: string,
  kind: "oversize" | "wrong_content",
): Promise<void> {
  await bridgeValue(bridge, "/api/control/upload", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user, kind }),
  });
}

/** Wait for the bot to send a DM with the given text. */
export async function waitDm(
  bridge: Bridge,
  user: string,
  match: RegExp,
  timeoutMs = 20_000,
): Promise<string> {
  const deadline = Date.now() + timeoutMs;
  let last: string[] = [];
  while (Date.now() < deadline) {
    last = (await bridgeValue(
      bridge,
      `/api/control/messages?user=${encodeURIComponent(user)}`,
    )) as string[];
    const found = last.find((message) => match.test(message));
    if (found) {
      return found;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(
    `no DM to ${user} matched ${match}; got ${JSON.stringify(last)}`,
  );
}

/** Close every gateway socket, or let the bot connect and restart it. */
export async function setGateway(
  bridge: Bridge,
  online: boolean,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/gateway", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ online }),
  });
}

export type WriterStatus = {
  state: "free" | "own" | "foreign";
  machine: string | null;
  epoch: number;
};

export async function writerStatus(bridge: Bridge): Promise<WriterStatus> {
  return (await bridgeValue(bridge, "/api/control/writer")) as WriterStatus;
}

/** Make `second-computer` the writer, as that computer's claim does. */
export async function holdWriterLock(
  bridge: Bridge,
  machine = "second-computer",
): Promise<WriterStatus> {
  return (await bridgeValue(bridge, "/api/control/writer", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "hold", machine }),
  })) as WriterStatus;
}

/** The host takes the writer role back. */
export async function takeOverWriter(bridge: Bridge): Promise<WriterStatus> {
  return (await bridgeValue(bridge, "/api/control/writer", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "takeover" }),
  })) as WriterStatus;
}

/** Write a manual backup and return its id. */
export async function createBackup(bridge: Bridge): Promise<string> {
  const value = (await bridgeValue(bridge, "/api/control/backup", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "create" }),
  })) as { id: string };
  return value.id;
}

/** Restore a backup by id and stop the bot, as the host restore does. */
export async function restoreBackup(
  bridge: Bridge,
  id: string,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/backup", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "restore", id }),
  });
}

/** Move the shared test clock. */
export async function advanceClock(
  bridge: Bridge,
  seconds: number,
): Promise<void> {
  await bridgeValue(bridge, "/api/control/clock", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ seconds }),
  });
}

/** Wait until the host audit log holds one entry with this action. */
export async function waitAuditAction(
  bridge: Bridge,
  action: string,
  timeoutMs = 20_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const value = (await bridgeValue(bridge, "/api/invoke", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ command: "host_audit_log", args: {} }),
    })) as Array<{ action: string }>;
    if (value.some((entry) => entry.action === action)) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(`no audit entry with the action ${action}`);
}

/** The event state, participant count, and clock. */
export async function eventState(bridge: Bridge): Promise<{
  event: { eventId: string; name: string; state: string } | null;
  participants: number;
  tracks: number;
  clock: number;
}> {
  return (await bridgeValue(bridge, "/api/control/state")) as {
    event: { eventId: string; name: string; state: string } | null;
    participants: number;
    tracks: number;
    clock: number;
  };
}

async function waitParticipantCount(
  bridge: Bridge,
  count: number,
  timeoutMs = 20_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const state = await eventState(bridge);
    if (state.participants >= count) {
      return;
    }
    await new Promise((done) => setTimeout(done, 40));
  }
  throw new Error(`timed out waiting for ${count} participants`);
}
